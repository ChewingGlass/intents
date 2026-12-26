//! `build_propose_v1` stores one `registry.execute`, with the payer, the expiry and the rent cap of
//! the proposal's inputs.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Instruction;
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsView, StepView};
use intents_spec::invocation::nested_call::NestedCallView;
use intents_spec::{AccountRole, Address, REGISTRY_PROGRAM};
use intents_squads as squads;

use common::{debug, spec, squad, staged_build, Squad};

/// `build_propose_v1` of the squads builder.
const BUILD_PROPOSE: [u8; 8] = [0x42, 0xaa, 0x06, 0xaf, 0xee, 0x3e, 0x1b, 0xed];
const TRANSACTION_INDEX: u64 = 1;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
const NO_EXPIRY: u64 = u64::MAX;
/// The one remaining account of the stored `execute`, which its step names as each of its four documents.
const DOCUMENT: Address = Address([7; 32]);

/// `bumps` holds only the signing count, and the call passes no signing account.
const NO_BUMPS: [u8; 5] = [1, 0, 0, 0, 0];

fn step<'a>() -> StepView<'a> {
    StepView {
        intent: b"intent",
        outputs: &[],
        builder_stated: &[],
        rent_cap: 0,
        accounts: &[0, 0, 0, 0],
        chain_len: AccountCount::default(),
        supplied: &[],
        nested_calls: &[],
        builder_program_data: AccountCount::default(),
        chained: None,
    }
}

fn args(step: StepView<'_>, expires_at: u64) -> ExecuteArgsView<'_> {
    ExecuteArgsView {
        steps: vec![step],
        expires_at,
        issued_at: 0,
        principal: None,
        relay_fee: None,
        guards: Vec::new(),
        labels: None,
    }
}

/// The vault as both payers of `execute`, the System program, the document, then `more`.
fn accounts(vault: &Address, more: &[(Address, AccountRole)]) -> Vec<AccountMetaV1> {
    let vault = (*vault, AccountRole::WritableSigner);

    [vault, vault, (SYSTEM_PROGRAM, AccountRole::Readonly), (DOCUMENT, AccountRole::Readonly)]
        .iter()
        .chain(more)
        .map(|(address, role)| AccountMetaV1 { address: *address, role: (*role).into() })
        .collect()
}

/// The instructions of a proposal that states no expiry and no rent cap, by the only member.
fn propose(squad: &mut Squad, data: &[u8], accounts: &[AccountMetaV1]) -> Result<Vec<Instruction>, String> {
    let member = spec(&squad.members.first().ok_or("no member")?.pubkey());
    let nested_call = NestedCallView { data, accounts }.bytes().map_err(debug)?;
    let nested_len = u32::try_from(nested_call.len()).map_err(debug)?.to_le_bytes();
    let absent = [0u8];
    let args = [&TRANSACTION_INDEX.to_le_bytes()[..], &absent, &absent, &absent, &nested_len, &nested_call, &NO_BUMPS];
    let named = [
        squad.multisig,
        member,
        squads::transaction_address(&squad.multisig, TRANSACTION_INDEX)?,
        squads::proposal_address(&squad.multisig, TRANSACTION_INDEX)?,
        squad.vault,
        SYSTEM_PROGRAM,
        spec(&Keypair::new().pubkey()),
    ];

    staged_build(&mut squad.svm, &[&BUILD_PROPOSE[..], &args.concat()].concat(), &named, &member)
}

#[test]
fn stores_the_nested_call_as_the_one_instruction() {
    let mut squad = squad(1).unwrap();
    let vault = squad.vault;
    let data = args(step(), NO_EXPIRY).instruction_data().unwrap();

    let built = propose(&mut squad, &data, &accounts(&vault, &[])).unwrap();
    let data_len = u16::try_from(data.len()).unwrap().to_le_bytes();
    let message = [
        &[1, 1, 0, 4][..],
        &vault.0,
        &SYSTEM_PROGRAM.0,
        &DOCUMENT.0,
        &REGISTRY_PROGRAM.0,
        &[1, 3, 4, 0, 0, 1, 2],
        &data_len,
        &data,
        &[0],
    ]
    .concat();
    let message_len = u32::try_from(message.len()).unwrap().to_le_bytes();

    assert_eq!(built.len(), 2);
    assert_eq!(built[0].data[8..], [&[0, 0][..], &message_len, &message, &[0]].concat());
}

#[test]
fn refuses_an_execute_that_differs_from_the_inputs() {
    let mut squad = squad(1).unwrap();
    let (vault, stranger) = (squad.vault, spec(&Keypair::new().pubkey()));
    let refused = |squad: &mut Squad, args: ExecuteArgsView<'_>, payer: &Address| {
        propose(squad, &args.instruction_data().unwrap(), &accounts(payer, &[])).unwrap_err()
    };

    assert_eq!(refused(&mut squad, args(step(), NO_EXPIRY), &stranger), "otherExecute");
    assert_eq!(refused(&mut squad, args(step(), 4_000_000_000), &vault), "otherExecute");
    assert_eq!(refused(&mut squad, args(StepView { rent_cap: 1, ..step() }, NO_EXPIRY), &vault), "otherExecute");
    assert_eq!(refused(&mut squad, args(StepView { nested_calls: &[1], ..step() }, NO_EXPIRY), &vault), "otherExecute");
}

/// The multisig signs for the vault and for the transaction's ephemeral signers only.
#[test]
fn refuses_a_new_account_that_is_no_ephemeral_signer() {
    let mut squad = squad(1).unwrap();
    let vault = squad.vault;
    let data = args(step(), NO_EXPIRY).instruction_data().unwrap();
    let new_account = (spec(&Keypair::new().pubkey()), AccountRole::WritableSigner);

    let refused = propose(&mut squad, &data, &accounts(&vault, &[new_account])).unwrap_err();

    assert_eq!(refused, "notEphemeralSigner");
}
