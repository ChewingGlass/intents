//! The multisig proposals of a staged landing ([`super::landing`]), as Squads vault transactions
//! signed by the vault at consecutive transaction indexes. The stage splits where the next publish
//! would put the create or the execute transaction over a v1 limit, and each part begins with the
//! policy changes. The flip is one vault transaction, so a flip over a v1 limit is refused. The
//! writer sends the buffer writes of the stage before the stage executes.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use intents_client::json::base58;
use intents_compiler::{parse_version, Id};
use intents_engine::payers::SYSTEM_PROGRAM;
use intents_planner::{Account, AccountMeta, Instruction};
use intents_registry_client::{self as registry, RegistryInstruction, UPGRADEABLE_LOADER};
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Address};
use intents_squads::{DoesNotFit, VaultStep, VaultTransaction};

use super::landing::Change;
use super::{implemented_index, implemented_version, index_of, place, Document, PublishPlan, StepSigner};
use crate::drift::PROGRAM_METADATA;
use crate::error::CliError;
use crate::registry::instruction;

/// The first byte of a Program Metadata account that holds data, as opposed to a buffer.
const METADATA_ACCOUNT: u8 = 2;
/// `SetData` with the `direct` data source, which copies the bytes of the buffer.
const SET_DATA: u8 = 3;
const DIRECT: u8 = 0;
const TRIM: u8 = 5;
const SYSTEM_TRANSFER: u32 = 2;
/// A Program Metadata account's header, before the stored bytes.
const METADATA_HEADER: usize = 96;
/// The runtime grows an account by at most this under one top-level instruction, such as the
/// vault transaction's execute.
const MAX_GROWTH: usize = 10_240;

/// The multisig whose vault is the registry authority, and the member who proposes.
pub struct LandingVault {
    pub multisig: Address,
    pub member: Address,
    /// The transaction index of the first stage transaction. The flip takes the index after the stage.
    pub first_index: u64,
    pub upgrade: Option<ProgramUpgrade>,
}

/// A loader-v3 upgrade of `program` from `buffer`, and the write of its IDL from `idl_buffer`. The
/// vault is the upgrade authority and the authority of the IDL buffer.
pub struct ProgramUpgrade {
    pub program: Address,
    pub buffer: Address,
    pub idl_buffer: Address,
    pub idl_format: StoredFormat,
    pub idl_rent: IdlRent,
}

/// The rent change of the IDL write. `SetData` adds no lamports, so the vault adds the rent of a
/// larger IDL first. After a smaller IDL, `Trim` returns the spare rent to the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdlRent {
    rent_to_add: u64,
    returns_spare_rent: bool,
}

impl IdlRent {
    /// The rent change of writing the IDL of `buffer` to `metadata`, by the Rent sysvar's data.
    pub fn read(metadata: &Account, buffer: &[u8], rent_sysvar: &[u8]) -> Result<Self, CliError> {
        let idl_len = buffer.len().checked_sub(METADATA_HEADER).ok_or("the IDL buffer is shorter than its header")?;

        if idl_len == 0 {
            return Err("the IDL buffer holds no IDL".into());
        }

        // A buffer's header and a metadata account's header have one length.
        let new_len = buffer.len();
        if new_len.saturating_sub(metadata.data.len()) > MAX_GROWTH {
            return Err(format!(
                "the IDL grows the IDL account by more than {MAX_GROWTH} bytes, the most that one transaction can add. \
                 Extend the IDL account with Program Metadata's extend first"
            )
            .into());
        }

        let minimum = intents_engine::rent_exempt_minimum(rent_sysvar, u64::try_from(new_len)?)?;

        Ok(Self {
            rent_to_add: minimum.saturating_sub(metadata.lamports),
            returns_spare_rent: metadata.lamports > minimum,
        })
    }
}

/// The encoding, compression and format bytes of the canonical `idl` account. `SetData` writes them
/// again, so the account keeps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredFormat {
    encoding: u8,
    compression: u8,
    format: u8,
}

impl StoredFormat {
    /// Reads the mutable Program Metadata account of `program`. The header holds the discriminator,
    /// the program at 1, the mutable flag at 65, and the encoding, compression and format at 83.
    pub fn read(program: &Address, data: &[u8]) -> Result<Self, CliError> {
        let byte = |at: usize| data.get(at).copied().ok_or("the IDL account is shorter than its header");

        if byte(0)? != METADATA_ACCOUNT || data.get(1..33) != Some(program.0.as_slice()) {
            return Err("the IDL account is not the Program Metadata account of the program".into());
        }

        if byte(65)? != 1 {
            return Err("the IDL account is immutable".into());
        }

        Ok(Self { encoding: byte(83)?, compression: byte(84)?, format: byte(85)? })
    }
}

/// The phases in the order that they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PhaseName {
    Stage,
    Flip,
}

impl PhaseName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Flip => "flip",
        }
    }
}

/// One vault transaction of a phase.
pub struct Phase {
    pub name: PhaseName,
    pub index: u64,
    pub inner: Vec<Instruction>,
    pub proposal: Vec<Instruction>,
}

pub struct LandingProposals {
    pub writes: Vec<Instruction>,
    pub phases: Vec<Phase>,
}

impl LandingProposals {
    pub fn json(&self) -> Value {
        let phase = |phase: &Phase| {
            json!({
                "index": phase.index,
                "inner": phase.inner.iter().map(instruction_json).collect::<Vec<_>>(),
                "proposal": phase.proposal.iter().map(instruction_json).collect::<Vec<_>>(),
            })
        };
        let named = |name: PhaseName| {
            let transactions = self.phases.iter().filter(|each| each.name == name).map(phase).collect::<Vec<_>>();
            (name.as_str().to_owned(), Value::from(transactions))
        };
        let phases = [PhaseName::Stage, PhaseName::Flip].map(named);

        Value::Object(
            std::iter::once((
                "writes".to_owned(),
                Value::from(self.writes.iter().map(instruction_json).collect::<Vec<_>>()),
            ))
            .chain(phases)
            .collect(),
        )
    }
}

fn instruction_json(instruction: &Instruction) -> Value {
    let accounts: Vec<Value> = instruction
        .accounts
        .iter()
        .map(|meta| {
            let (writable, signer) = match meta.role {
                AccountRole::Readonly => (false, false),
                AccountRole::Writable => (true, false),
                AccountRole::ReadonlySigner => (false, true),
                AccountRole::WritableSigner => (true, true),
            };
            json!({ "address": base58(&meta.address), "writable": writable, "signer": signer })
        })
        .collect();
    let data = intents_client::json::hex(&instruction.data);

    json!({ "program": base58(&instruction.program), "accounts": accounts, "data": data })
}

impl PublishPlan<'_> {
    /// The buffer writes and the vault transactions of the landing of `changes`. The sync's authority
    /// is the vault. A landing with nothing to flip takes no flip transaction.
    pub fn landing_proposals(&self, changes: &[Change], vault: &LandingVault) -> Result<LandingProposals, CliError> {
        let policies: BTreeSet<&str> = changes
            .iter()
            .filter(|change| change.approved_by_us())
            .filter_map(|change| change.interface.as_deref())
            .collect();
        let policy = |on: bool| -> Result<Vec<Instruction>, CliError> {
            policies.iter().map(|interface| Ok(instruction(&self.policy(interface, on)?))).collect()
        };
        let registry_only = |list: Vec<RegistryInstruction>| list.iter().map(instruction).collect::<Vec<_>>();
        let each = |step: &dyn Fn(&Change) -> Result<Vec<RegistryInstruction>, CliError>| {
            changes.iter().map(step).collect::<Result<Vec<_>, CliError>>().map(|lists| registry_only(lists.concat()))
        };

        let interfaces_first = changes
            .iter()
            .filter(|change| change.interface.is_none())
            .chain(changes.iter().filter(|change| change.interface.is_some()));
        let published =
            interfaces_first.map(|change| self.publication(change)).collect::<Result<Vec<_>, CliError>>()?;
        let writes = published.iter().flat_map(|each| &each.writes).map(instruction).collect();
        let publishes = registry_only(published.into_iter().flat_map(|each| each.publish).collect());
        let stage = vault_transaction_parts(vault, &policy(false)?, publishes)?;

        let upgrade = vault.upgrade.as_ref().map(|upgrade| self.upgrade(upgrade)).transpose()?.unwrap_or_default();
        let flip =
            [each(&|change| self.refuse(change))?, upgrade, each(&|change| self.open(change))?, policy(true)?].concat();
        let flip_index = vault.first_index.checked_add(u64::try_from(stage.len())?);
        let flip_index = flip_index.ok_or("the transaction index overflows")?;

        if let Some(over) = exceeded(vault, &flip)? {
            return Err(format!("the flip must be one vault transaction, and {}", describe(&over)).into());
        }

        let phases = stage
            .into_iter()
            .zip(vault.first_index..)
            .map(|(inner, index)| self.phase(vault, PhaseName::Stage, index, inner))
            .chain((!flip.is_empty()).then(|| self.phase(vault, PhaseName::Flip, flip_index, flip)))
            .collect::<Result<Vec<_>, CliError>>()?;

        Ok(LandingProposals { writes, phases })
    }

    fn phase(
        &self,
        vault: &LandingVault,
        name: PhaseName,
        index: u64,
        inner: Vec<Instruction>,
    ) -> Result<Phase, CliError> {
        let transaction =
            VaultTransaction { multisig: &vault.multisig, index, proposer: &vault.member, instructions: &inner };
        let proposal = transaction.create()?;

        Ok(Phase { name, index, inner, proposal })
    }

    fn policy(&self, interface: &str, on: bool) -> Result<RegistryInstruction, CliError> {
        let id = parse_id(interface)?;

        Ok(self.change(&id, index_of(DocumentKind::Interface, &id)?).set_approval_policy(on))
    }

    /// The buffer writes and the `publish` of the change's new version.
    fn publication(&self, change: &Change) -> Result<Published, CliError> {
        let id = parse_id(&change.id)?;
        let version = parse_version(&change.next)?;
        let implementation =
            self.catalog.implementations().find(|compiled| compiled.id == id && compiled.version == version);
        let interface = self.catalog.interfaces().find(|compiled| compiled.id == id && compiled.version == version);
        let document = match (implementation, interface) {
            (Some(compiled), _) => Document {
                id: &compiled.id,
                version: &compiled.version,
                bytes: &compiled.bytes,
                at: place(DocumentKind::Implementation, &compiled.id, &compiled.version)?,
                interface_index: Some(implemented_index(compiled)?),
                interface_version: Some(implemented_version(compiled)?),
                kind: DocumentKind::Implementation,
            },
            (None, Some(compiled)) => Document {
                id: &compiled.id,
                version: &compiled.version,
                bytes: &compiled.bytes,
                at: place(DocumentKind::Interface, &compiled.id, &compiled.version)?,
                interface_index: None,
                interface_version: None,
                kind: DocumentKind::Interface,
            },
            (None, None) => return Err(format!("the tree has no {}@{}", change.id, change.next).into()),
        };

        let transactions = self.publish_step(&document)?.map(|step| step.transactions).unwrap_or_default();
        let (writer, authority): (Vec<_>, Vec<_>) =
            transactions.into_iter().partition(|transaction| transaction.signer == StepSigner::Writer);
        let flatten = |list: Vec<super::StepTransaction>| list.into_iter().flat_map(|each| each.instructions).collect();

        Ok(Published { writes: flatten(writer), publish: flatten(authority) })
    }

    /// Refuses the old head of a changed implementation. Where another organization approves, the
    /// head moves to the new version, and the old version is removed.
    fn refuse(&self, change: &Change) -> Result<Vec<RegistryInstruction>, CliError> {
        let Some(interface) = change.interface.as_deref() else { return Ok(Vec::new()) };

        let id = parse_id(&change.id)?;
        let head = change.head.as_deref().map(parse_version).transpose()?;
        let next = parse_version(&change.next)?;
        let indexed = self.change(&id, index_of(DocumentKind::Implementation, &id)?);

        match (change.approved_by_us(), head) {
            (true, Some(head)) => Ok(vec![self.approval_of(interface, &id)?.unapprove_version(&head)]),
            (true, None) => Ok(Vec::new()),
            (false, None) => Ok(vec![indexed.set_head(&next)]),
            (false, Some(head)) => {
                let version_account = place(DocumentKind::Implementation, &id, &head)?.version;
                Ok(vec![indexed.set_head(&next), indexed.remove(&head, &version_account, &self.authority)])
            }
        }
    }

    /// Moves the head of a changed interface, or of an implementation that we approve, and approves
    /// the implementation.
    fn open(&self, change: &Change) -> Result<Vec<RegistryInstruction>, CliError> {
        let id = parse_id(&change.id)?;
        let next = parse_version(&change.next)?;

        match change.interface.as_deref() {
            None => Ok(vec![self.change(&id, index_of(DocumentKind::Interface, &id)?).set_head(&next)]),
            Some(_) if !change.approved_by_us() => Ok(Vec::new()),
            Some(interface) => Ok(vec![
                self.change(&id, index_of(DocumentKind::Implementation, &id)?).set_head(&next),
                self.approval_of(interface, &id)?.approve(&self.authority, &next),
            ]),
        }
    }

    fn approval_of(&self, interface: &str, implementation: &Id) -> Result<registry::Approval, CliError> {
        let interface = parse_id(interface)?;

        self.approval(&interface, &index_of(DocumentKind::Interface, &interface)?, implementation)
    }

    /// `Upgrade` of the upgradeable loader, then `SetData` of the program's canonical IDL account with
    /// the rent change of [`IdlRent`].
    fn upgrade(&self, upgrade: &ProgramUpgrade) -> Result<Vec<Instruction>, CliError> {
        let program_data = registry::builder_program_data_address(&upgrade.program)?;
        let meta = |address: Address, role: AccountRole| AccountMeta { address, role };

        let loader_accounts = vec![
            meta(program_data, AccountRole::Writable),
            meta(upgrade.program, AccountRole::Writable),
            meta(upgrade.buffer, AccountRole::Writable),
            meta(self.authority, AccountRole::Writable),
            meta(intents_engine::RENT_SYSVAR, AccountRole::Readonly),
            meta(intents_planner::CLOCK_SYSVAR, AccountRole::Readonly),
            meta(self.authority, AccountRole::ReadonlySigner),
        ];
        let loader_upgrade =
            Instruction { program: UPGRADEABLE_LOADER, accounts: loader_accounts, data: 3u32.to_le_bytes().to_vec() };

        let metadata = crate::commands::drift::metadata_address(&upgrade.program)?;
        let format = upgrade.idl_format;
        let fund = Instruction {
            program: SYSTEM_PROGRAM,
            accounts: vec![meta(self.authority, AccountRole::WritableSigner), meta(metadata, AccountRole::Writable)],
            data: [&SYSTEM_TRANSFER.to_le_bytes()[..], &upgrade.idl_rent.rent_to_add.to_le_bytes()].concat(),
        };
        let set_data = Instruction {
            program: PROGRAM_METADATA,
            accounts: vec![
                meta(metadata, AccountRole::Writable),
                meta(self.authority, AccountRole::ReadonlySigner),
                meta(upgrade.idl_buffer, AccountRole::Readonly),
                meta(upgrade.program, AccountRole::Readonly),
                meta(program_data, AccountRole::Readonly),
            ],
            data: vec![SET_DATA, format.encoding, format.compression, format.format, DIRECT],
        };
        let trim = Instruction {
            program: PROGRAM_METADATA,
            accounts: vec![
                meta(metadata, AccountRole::Writable),
                meta(self.authority, AccountRole::ReadonlySigner),
                meta(upgrade.program, AccountRole::Readonly),
                meta(program_data, AccountRole::Readonly),
                meta(self.authority, AccountRole::Writable),
                meta(intents_engine::RENT_SYSVAR, AccountRole::Readonly),
            ],
            data: vec![TRIM],
        };

        let IdlRent { rent_to_add, returns_spare_rent } = upgrade.idl_rent;
        let instructions = [
            Some(loader_upgrade),
            (rent_to_add > 0).then_some(fund),
            Some(set_data),
            returns_spare_rent.then_some(trim),
        ];

        Ok(instructions.into_iter().flatten().collect())
    }
}

fn exceeded(vault: &LandingVault, instructions: &[Instruction]) -> Result<Option<DoesNotFit>, CliError> {
    let transaction =
        VaultTransaction { multisig: &vault.multisig, index: vault.first_index, proposer: &vault.member, instructions };
    Ok(transaction.exceeded_limit()?)
}

/// `body` in order, in as few vault transactions as the v1 limits allow, each one after `prefix`.
fn vault_transaction_parts(
    vault: &LandingVault,
    prefix: &[Instruction],
    body: Vec<Instruction>,
) -> Result<Vec<Vec<Instruction>>, CliError> {
    body.into_iter().try_fold(Vec::<Vec<Instruction>>::new(), |mut parts, next| {
        let extended = parts.last().map(|last| [last.as_slice(), std::slice::from_ref(&next)].concat());

        match (extended, parts.last_mut()) {
            (Some(extended), Some(last)) if exceeded(vault, &extended)?.is_none() => *last = extended,
            _ => {
                let alone = [prefix, std::slice::from_ref(&next)].concat();
                if let Some(over) = exceeded(vault, &alone)? {
                    return Err(format!("one instruction alone is over a v1 limit: {}", describe(&over)).into());
                }

                parts.push(alone);
            }
        }

        Ok(parts)
    })
}

fn describe(over: &DoesNotFit) -> String {
    let step = match over.step {
        VaultStep::Create => "vault_transaction_create",
        VaultStep::Execute => "vault_transaction_execute",
    };

    format!("the {step} transaction uses {} of {} {}", over.used, over.max, over.limit.as_text())
}

struct Published {
    writes: Vec<RegistryInstruction>,
    publish: Vec<RegistryInstruction>,
}

fn parse_id(text: &str) -> Result<Id, CliError> {
    let (organization, name) = text.split_once('/').ok_or_else(|| format!("`{text}` is not <organization>/<name>"))?;

    Ok(Id { organization: organization.to_owned(), name: name.to_owned() })
}

#[cfg(test)]
mod tests;
