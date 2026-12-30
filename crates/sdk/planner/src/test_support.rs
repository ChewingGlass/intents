//! Compiled example documents, and builder results written as a builder writes them.

use bytemuck::bytes_of;
use intents_compiler::Catalog;
use intents_spec::builder::{BuiltHeaderV1, ResultKind, ResultPointerV1};
use intents_spec::wire::{PodU16, PodU32};
use intents_spec::{AccountRole, Address};

use crate::{
    Account, AccountMap, ChainedInputV1, Estimates, IntentDocuments, Payers, PlanRequest, ReturnData, SimulationResult,
};

pub(crate) const BUILDER: Address = Address([0x42; 32]);
pub(crate) const SCRATCH: Address = Address([0x5c; 32]);

/// `5ZWj7a1f8tWkjBESHKgrLmXshuXxqeY9SYcfbshpAqPG` pays the fee of every test plan, and the rent
/// unless the documents name another rent payer.
pub(crate) const PAYER: &str = "5ZWj7a1f8tWkjBESHKgrLmXshuXxqeY9SYcfbshpAqPG";
/// The organizations that publish the test documents.
const ORGANIZATIONS: [&str; 2] = ["solana.org", "chewing.glass"];

/// The folder that holds a folder of definitions for each organization.
pub(crate) const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions");

/// A catalog that knows the publisher of every test document.
pub(crate) fn publishers() -> Catalog {
    ORGANIZATIONS.iter().fold(Catalog::default(), |catalog, name| {
        catalog.with_publisher(name, intents_registry_client::organization_address(name).unwrap())
    })
}

/// The text of the document at `path`, such as `interfaces/vault/deposit`, in the `compiled` folder
/// of the first organization that holds it.
pub(crate) fn definition_text(path: &str) -> String {
    ORGANIZATIONS
        .iter()
        .find_map(|organization| {
            std::fs::read_to_string(format!("{DEFINITIONS}/{organization}/compiled/{path}.json")).ok()
        })
        .unwrap()
}

/// A chain that holds the clock and the account of each organization that publishes the test
/// documents.
pub(crate) fn chain() -> AccountMap {
    chain_of(&ORGANIZATIONS)
}

/// A chain that holds the clock and the account of each of `organizations`, as the registry writes it.
pub(crate) fn chain_of(organizations: &[&str]) -> AccountMap {
    let mut chain = AccountMap::default();
    for organization in organizations {
        let data = intents_registry_client::organization_data(organization).unwrap();
        let account = Account { owner: intents_registry_client::REGISTRY_PROGRAM, lamports: 1, data };
        let address = intents_registry_client::organization_address(organization).unwrap();
        chain.insert_fetched(&[address], vec![Some(account)]);
    }

    let sysvars = [crate::programs::CLOCK_SYSVAR, intents_engine::RENT_SYSVAR];
    chain.insert_fetched(&sysvars, vec![Some(clock()), Some(rent())]);

    chain
}

/// The Unix time of every test plan's clock: 2026-11-14T20:00:00Z.
pub(crate) const NOW: u64 = 1_794_686_400;

/// A Clock sysvar at slot 1000 and `NOW`.
fn clock() -> Account {
    let unix_timestamp = i64::try_from(NOW).unwrap().to_le_bytes();
    let data = [&1_000u64.to_le_bytes()[..], &[0; 24], &unix_timestamp].concat();

    Account { owner: Address([0; 32]), lamports: 1, data }
}

/// The Rent sysvar of mainnet: 3,480 lamports a byte-year, exempt at 2 years.
pub(crate) fn rent() -> Account {
    let data = [&3_480u64.to_le_bytes()[..], &2.0f64.to_le_bytes(), &[50]].concat();

    Account { owner: Address([0; 32]), lamports: 1, data }
}

pub(crate) struct Compiled {
    pub(crate) interface: Vec<u8>,
    pub(crate) implementation: Vec<u8>,
    pub(crate) intent: Vec<u8>,
    payer: Address,
    rent_payer: Address,
    chained: Vec<ChainedInputV1>,
    estimates: Estimates,
}

impl Compiled {
    /// The documents of one intent, whose plan `payer` pays the fee and the rent of.
    pub(crate) fn new(interface: Vec<u8>, implementation: Vec<u8>, intent: Vec<u8>, payer: Address) -> Self {
        Self {
            interface,
            implementation,
            intent,
            payer,
            rent_payer: payer,
            chained: Vec::new(),
            estimates: Estimates::default(),
        }
    }

    pub(crate) fn documents(&self) -> IntentDocuments<'_> {
        IntentDocuments {
            interface: &self.interface,
            implementation: &self.implementation,
            intent: &self.intent,
            nested: &[],
            chained: &self.chained,
        }
    }

    pub(crate) fn compile(implementation: &str, intent: &str) -> Self {
        let interface = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json");

        Self::compile_with_interface(interface, implementation, intent)
    }

    pub(crate) fn compile_with_interface(interface: &str, implementation: &str, intent: &str) -> Self {
        let mut catalog = publishers().compile_every_read_interface(std::path::Path::new(DEFINITIONS));
        let interface = catalog.compile_interface(interface).unwrap().bytes.clone();
        let implementation = catalog.compile_implementation(implementation).unwrap().bytes.clone();

        let intent = catalog.compile_intent(intent).unwrap().bytes;

        Self::new(interface, implementation, intent, account(PAYER))
    }

    pub(crate) fn system_transfer(intent: &str) -> Self {
        Self::compile(
            include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json"),
            intent,
        )
    }

    pub(crate) fn spl_transfer() -> Self {
        Self::compile(
            include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json"),
            include_str!("../../../../fixtures/intents/spl-token-transfer.json"),
        )
    }

    /// `privacyRings.token.transfer`, which names its circuit, so the catalog compiles the circuit first.
    pub(crate) fn privacy_transfer() -> Self {
        let mut catalog = publishers().compile_every_read_interface(std::path::Path::new(DEFINITIONS));
        catalog
            .compile_circuit(include_str!(
                "../../../../definitions/chewing.glass/circuits/privacyRings/confidential.json"
            ))
            .unwrap();
        let interface = catalog.compile_interface(include_str!(
            "../../../../definitions/solana.org/compiled/interfaces/token/transfer.json"
        ));
        let interface = interface.unwrap().bytes.clone();
        let implementation = catalog
            .compile_implementation(include_str!(
                "../../../../definitions/chewing.glass/compiled/implementations/privacyRings/token/transfer.json"
            ))
            .unwrap()
            .bytes
            .clone();
        let intent =
            SYSTEM_TRANSFER.replace("solana.org/system.token.transfer", "chewing.glass/privacyRings.token.transfer");
        let intent = catalog.compile_intent(&intent).unwrap().bytes;

        Self::new(interface, implementation, intent, account(PAYER))
    }

    /// The Token-2022 implementation, with its builder at `BUILDER`. The sender pays the rent.
    pub(crate) fn token_2022_transfer() -> Self {
        let implementation =
            include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/transfer.json");
        let builder = bs58::encode(BUILDER.0).into_string();
        let compiled = Self::compile(
            &implementation.replace("Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp", &builder),
            include_str!("../../../../fixtures/intents/token-2022-transfer.json"),
        );

        Self { rent_payer: account("7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU"), ..compiled }
    }
}

/// A plan of `intents`, paid by the first one's payers.
pub(crate) fn request<'a>(intents: &[&'a Compiled], priority_fee_lamports: u64) -> PlanRequest<'a> {
    let first = intents.first().unwrap();

    PlanRequest {
        reviewer: None,
        intents: intents.iter().map(|compiled| compiled.documents()).collect(),
        payers: Payers { fee: &first.payer, rent: &first.rent_payer },
        priority_fee_lamports,
        valid_for_seconds: intents_compiler::DEFAULT_VALID_FOR_SECONDS,
        expires_at: None,
        labels: None,
        display_names: &[],
        delivery: crate::Delivery::BuiltOnly,
        principal: None,
        issued_at: 0,
        relay_fee: None,
        estimates: &first.estimates,
    }
}

pub(crate) const SYSTEM_TRANSFER: &str = include_str!("../../../../fixtures/intents/system-transfer.json");

pub(crate) fn account(address: &str) -> Address {
    Address(bs58::decode(address).into_vec().unwrap().try_into().unwrap())
}

/// A staged result: the pointer in return data, and the result at offset 0 of scratch.
pub(crate) fn staged(kind: ResultKind, result: &[u8]) -> SimulationResult {
    let pointer = ResultPointerV1 {
        kind: kind.into(),
        account_index: 0,
        offset: PodU32::new(0),
        len: PodU32::new(u32::try_from(result.len()).unwrap()),
    };

    SimulationResult {
        return_data: Some(ReturnData { program: BUILDER, data: bytes_of(&pointer).to_vec() }),
        accounts: vec![Some(Account { owner: BUILDER, lamports: 72_161_280, data: [result, &[0; 64]].concat() })],
        ..SimulationResult::default()
    }
}

pub(crate) fn more_accounts(addresses: &[Address]) -> SimulationResult {
    let bytes: Vec<u8> = addresses.iter().flat_map(|address| address.0).collect();

    staged(ResultKind::MoreAccounts, &[&[u8::try_from(addresses.len()).unwrap()][..], &bytes].concat())
}

/// A `BuiltV1` result with one instruction of the call's first account. The rent payer funds it from
/// its slot, the call's account at `last`, and the call's second account is writable.
pub(crate) fn built_with_rent_payer(last: u8) -> SimulationResult {
    let header = BuiltHeaderV1 {
        kind: ResultKind::Built.into(),
        outputs_len: PodU16::new(0),
        stated_len: PodU16::new(0),
        inline_count: 0,
    };
    let instruction =
        [1, 0, 2, 1, 0, last, u8::from(AccountRole::WritableSigner), 1, u8::from(AccountRole::Writable), 9];

    staged(ResultKind::Built, &[bytes_of(&header), &instruction].concat())
}

/// A `BuiltV1` result with one instruction of the call's first account, which names `inline` with
/// `role`. A call of `call_accounts` accounts puts the inline address at that index.
pub(crate) fn built_naming_inline(inline: Address, call_accounts: u8, role: AccountRole) -> SimulationResult {
    let header = BuiltHeaderV1 {
        kind: ResultKind::Built.into(),
        outputs_len: PodU16::new(0),
        stated_len: PodU16::new(0),
        inline_count: 1,
    };
    let instruction = [1, 0, 1, 1, 0, call_accounts, u8::from(role), 9];

    staged(ResultKind::Built, &[bytes_of(&header), &inline.0, &instruction].concat())
}

pub(crate) fn refused(code: &str, message: &str) -> SimulationResult {
    let lengths =
        [&[u8::try_from(code.len()).unwrap()][..], &PodU16::new(u16::try_from(message.len()).unwrap()).0].concat();

    staged(ResultKind::Refused, &[&lengths[..], code.as_bytes(), message.as_bytes()].concat())
}

/// The 165 bytes of an SPL token account, with its mint, its owner, and its amount.
pub(crate) fn token_account(mint: Address, owner: Address, amount: u64) -> Vec<u8> {
    [&mint.0[..], &owner.0, &amount.to_le_bytes(), &[0; 165 - 72]].concat()
}
