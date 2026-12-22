//! Batches that the proposer stores with Squads' own instructions, outside the registry. They hold any
//! message, so a test stores the ones that `multisig.addToBatch` refuses.

use anchor_v2_testing::Signer;
use intents_planner::AccountMeta;
use intents_registry_client::{borsh_bytes, instruction_discriminator};
use intents_spec::{AccountRole, Address as SpecAddress};

use super::batch::BATCH;
use super::checked::Compact;
use super::*;

/// The proposer's batch at [`BATCH`], which it creates and fills.
pub(super) struct RawBatch {
    multisig: SpecAddress,
    proposer: SpecAddress,
    batch: SpecAddress,
    proposal: SpecAddress,
}

impl RawBatch {
    /// A draft batch with no transaction.
    pub(super) fn create(setup: &mut Setup) -> Result<Self, Failure> {
        let multisig = spec_address(&setup.multisig);
        let batch = Self {
            multisig,
            proposer: spec_address(&setup.proposer.pubkey()),
            batch: squads::transaction_address(&multisig, BATCH).map_err(failure)?,
            proposal: squads::proposal_address(&multisig, BATCH).map_err(failure)?,
        };
        let accounts = |multisig: AccountRole, created: SpecAddress| {
            [(batch.multisig, multisig), (created, AccountRole::Writable)].into_iter().chain(batch.payer()).collect()
        };
        let create = instruction("batch_create", &[0, 0], accounts(AccountRole::Writable, batch.batch));
        let draft = [&BATCH.to_le_bytes()[..], &[1]].concat();
        let propose = instruction("proposal_create", &draft, accounts(AccountRole::Readonly, batch.proposal));
        batch.send(setup, &[create, propose])?;

        Ok(batch)
    }

    /// Adds `message` as transaction `number`.
    pub(super) fn add(&self, setup: &mut Setup, number: u32, message: &Compact) -> Result<(), Failure> {
        let transaction = batch_transaction(&self.multisig, number);
        let accounts = [
            (self.multisig, AccountRole::Readonly),
            (self.proposal, AccountRole::Readonly),
            (self.batch, AccountRole::Writable),
            (spec_address(&transaction), AccountRole::Writable),
        ];
        let data = add_args(&message.encode(&message.signers())?)?;

        self.send(
            setup,
            &[instruction("batch_add_transaction", &data, accounts.into_iter().chain(self.payer()).collect())],
        )
    }

    pub(super) fn activate(&self, setup: &mut Setup) -> Result<(), Failure> {
        let accounts = vec![
            (self.multisig, AccountRole::Readonly),
            (self.proposer, AccountRole::WritableSigner),
            (self.proposal, AccountRole::Writable),
        ];

        self.send(setup, &[instruction("proposal_activate", &[], accounts)])
    }

    /// The batch and its proposal, which [`Self::restore`] puts back.
    pub(super) fn snapshot(&self, setup: &Setup) -> Option<Snapshot> {
        let accounts = [self.batch, self.proposal].map(|address| setup.svm.get_account(&solana(&address)));
        let [Some(batch), Some(proposal)] = accounts else { return None };

        Some(Snapshot { batch, proposal })
    }

    pub(super) fn restore(&self, setup: &mut Setup, snapshot: Snapshot) -> Result<(), Failure> {
        for (address, account) in [(self.batch, snapshot.batch), (self.proposal, snapshot.proposal)] {
            setup.svm.set_account(solana(&address), account).map_err(|error| failure(format!("{error:?}")))?;
        }

        Ok(())
    }

    /// The proposer, which signs and pays the rent, and the System program.
    fn payer(&self) -> [(SpecAddress, AccountRole); 3] {
        [
            (self.proposer, AccountRole::ReadonlySigner),
            (self.proposer, AccountRole::WritableSigner),
            (SpecAddress::default(), AccountRole::Readonly),
        ]
    }

    fn send(&self, setup: &mut Setup, instructions: &[Instruction]) -> Result<(), Failure> {
        let proposer = setup.proposer.insecure_clone();

        send(&mut setup.svm, &proposer, instructions, &[&proposer])
    }
}

/// The account of transaction `number` of the batch at [`BATCH`].
pub(super) fn batch_transaction(multisig: &SpecAddress, number: u32) -> Address {
    let (index, number) = (BATCH.to_le_bytes(), number.to_le_bytes());
    let seeds: [&[u8]; 6] = [b"multisig", &multisig.0, b"transaction", &index, b"batch_transaction", &number];

    Address::find_program_address(&seeds, &solana(&squads::SQUADS_PROGRAM)).0
}

pub(super) struct Snapshot {
    batch: solana_account::Account,
    proposal: solana_account::Account,
}

/// The arguments of `batch_add_transaction` for `message`, with no ephemeral signer.
pub(super) fn add_args(message: &[u8]) -> Result<Vec<u8>, Failure> {
    let message = borsh_bytes(message).ok_or_else(|| failure("the message is too long".to_owned()))?;

    Ok([&[0][..], &message].concat())
}

fn instruction(name: &str, args: &[u8], accounts: Vec<(SpecAddress, AccountRole)>) -> Instruction {
    Instruction {
        program: squads::SQUADS_PROGRAM,
        accounts: accounts.into_iter().map(|(address, role)| AccountMeta { address, role }).collect(),
        data: [&instruction_discriminator(name)[..], args].concat(),
    }
}
