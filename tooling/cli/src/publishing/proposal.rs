//! The multisig proposals of a staged landing ([`super::landing`]), as Squads vault transactions
//! signed by the vault at consecutive transaction indexes. The stage splits where the next publish
//! would put the create or the execute transaction over a v1 limit, and each part begins with the
//! policy changes. The flip is one vault transaction, so a flip over a v1 limit is refused. The
//! writer sends the buffer writes of the stage before the stage executes.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use intents_client::json::base58;
use intents_compiler::{parse_version, Id};
use intents_planner::{AccountMeta, Instruction};
use intents_registry_client::{self as registry, RegistryInstruction, UPGRADEABLE_LOADER};
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Address};
use intents_squads::{DoesNotFit, VaultStep, VaultTransaction};

use super::landing::Change;
use super::{implemented_index, implemented_version, index_of, place, Document, StepSigner, Sync};
use crate::registry::instruction;

const RENT_SYSVAR: &str = "SysvarRent111111111111111111111111111111111";
const CLOCK_SYSVAR: &str = "SysvarC1ock11111111111111111111111111111111";
const PROGRAM_METADATA: &str = "ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S";
/// The first byte of a Program Metadata account that holds data, as opposed to a buffer.
const METADATA_ACCOUNT: u8 = 2;
/// `SetData` with the `direct` data source, which copies the bytes of the buffer.
const SET_DATA: u8 = 3;
const DIRECT: u8 = 0;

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
    pub fn read(program: &Address, data: &[u8]) -> Result<Self, String> {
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
    let data: String = instruction.data.iter().map(|byte| format!("{byte:02x}")).collect();

    json!({ "program": base58(&instruction.program), "accounts": accounts, "data": data })
}

impl Sync<'_> {
    /// The buffer writes and the vault transactions of the landing of `changes`. The sync's authority
    /// is the vault. A landing with nothing to flip takes no flip transaction.
    pub fn landing_proposals(&self, changes: &[Change], vault: &LandingVault) -> Result<LandingProposals, String> {
        let policies: BTreeSet<&str> = changes
            .iter()
            .filter(|change| change.approved_by_us())
            .filter_map(|change| change.interface.as_deref())
            .collect();
        let policy = |on: bool| -> Result<Vec<Instruction>, String> {
            policies.iter().map(|interface| Ok(instruction(&self.policy(interface, on)?))).collect()
        };
        let registry_only = |list: Vec<RegistryInstruction>| list.iter().map(instruction).collect::<Vec<_>>();
        let each = |step: &dyn Fn(&Change) -> Result<Vec<RegistryInstruction>, String>| {
            changes.iter().map(step).collect::<Result<Vec<_>, String>>().map(|lists| registry_only(lists.concat()))
        };

        let interfaces_first = changes
            .iter()
            .filter(|change| change.interface.is_none())
            .chain(changes.iter().filter(|change| change.interface.is_some()));
        let published = interfaces_first.map(|change| self.publication(change)).collect::<Result<Vec<_>, String>>()?;
        let writes = published.iter().flat_map(|each| &each.writes).map(instruction).collect();
        let publishes = registry_only(published.into_iter().flat_map(|each| each.publish).collect());
        let stage = vault_transaction_parts(vault, &policy(false)?, publishes)?;

        let upgrade = vault.upgrade.as_ref().map(|upgrade| self.upgrade(upgrade)).transpose()?.unwrap_or_default();
        let flip =
            [each(&|change| self.refuse(change))?, upgrade, each(&|change| self.open(change))?, policy(true)?].concat();
        let flip_index = vault.first_index.checked_add(u64::try_from(stage.len()).map_err(|error| error.to_string())?);
        let flip_index = flip_index.ok_or("the transaction index overflows")?;

        if let Some(over) = exceeded(vault, &flip)? {
            return Err(format!("the flip must be one vault transaction, and {}", describe(&over)));
        }

        let phases = stage
            .into_iter()
            .zip(vault.first_index..)
            .map(|(inner, index)| self.phase(vault, PhaseName::Stage, index, inner))
            .chain((!flip.is_empty()).then(|| self.phase(vault, PhaseName::Flip, flip_index, flip)))
            .collect::<Result<Vec<_>, String>>()?;

        Ok(LandingProposals { writes, phases })
    }

    fn phase(
        &self,
        vault: &LandingVault,
        name: PhaseName,
        index: u64,
        inner: Vec<Instruction>,
    ) -> Result<Phase, String> {
        let transaction =
            VaultTransaction { multisig: &vault.multisig, index, proposer: &vault.member, instructions: &inner };
        let proposal = transaction.create()?;

        Ok(Phase { name, index, inner, proposal })
    }

    fn policy(&self, interface: &str, on: bool) -> Result<RegistryInstruction, String> {
        let id = parse_id(interface)?;

        Ok(self.change(&id, index_of(DocumentKind::Interface, &id)?).set_approval_policy(on))
    }

    /// The buffer writes and the `publish` of the change's new version.
    fn publication(&self, change: &Change) -> Result<Published, String> {
        let id = parse_id(&change.id)?;
        let version = parse_version(&change.next).map_err(|error| error.to_string())?;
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
            (None, None) => return Err(format!("the tree has no {}@{}", change.id, change.next)),
        };

        let transactions = self.publish_step(&document)?.map(|step| step.transactions).unwrap_or_default();
        let (writer, authority): (Vec<_>, Vec<_>) =
            transactions.into_iter().partition(|transaction| transaction.signer == StepSigner::Writer);
        let flatten = |list: Vec<super::StepTransaction>| list.into_iter().flat_map(|each| each.instructions).collect();

        Ok(Published { writes: flatten(writer), publish: flatten(authority) })
    }

    /// Refuses the old head of a changed implementation. Where another organization approves, the
    /// head moves to the new version, and the old version is removed.
    fn refuse(&self, change: &Change) -> Result<Vec<RegistryInstruction>, String> {
        let Some(interface) = change.interface.as_deref() else { return Ok(Vec::new()) };

        let id = parse_id(&change.id)?;
        let head = change.head.as_deref().map(parse_version).transpose().map_err(|error| error.to_string())?;
        let next = parse_version(&change.next).map_err(|error| error.to_string())?;
        let indexed = self.change(&id, index_of(DocumentKind::Implementation, &id)?);

        match (change.approved_by_us(), head) {
            (true, Some(head)) => Ok(vec![self.approval_of(interface, &id)?.unapprove(&self.authority, Some(&head))]),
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
    fn open(&self, change: &Change) -> Result<Vec<RegistryInstruction>, String> {
        let id = parse_id(&change.id)?;
        let next = parse_version(&change.next).map_err(|error| error.to_string())?;

        match change.interface.as_deref() {
            None => Ok(vec![self.change(&id, index_of(DocumentKind::Interface, &id)?).set_head(&next)]),
            Some(_) if !change.approved_by_us() => Ok(Vec::new()),
            Some(interface) => Ok(vec![
                self.change(&id, index_of(DocumentKind::Implementation, &id)?).set_head(&next),
                self.approval_of(interface, &id)?.approve(&self.authority, &next),
            ]),
        }
    }

    fn approval_of(&self, interface: &str, implementation: &Id) -> Result<registry::Approval, String> {
        let interface = parse_id(interface)?;

        self.approval(&interface, &index_of(DocumentKind::Interface, &interface)?, implementation)
    }

    /// `Upgrade` of the upgradeable loader, then `SetData` of the program's canonical IDL account.
    fn upgrade(&self, upgrade: &ProgramUpgrade) -> Result<Vec<Instruction>, String> {
        let program_data =
            registry::builder_program_data_address(&upgrade.program).map_err(|error| error.to_string())?;
        let decoded = |text: &str| intents_client::json::from_base58(text).ok_or("a fixed address does not decode");
        let meta = |address: Address, role: AccountRole| AccountMeta { address, role };

        let loader_accounts = vec![
            meta(program_data, AccountRole::Writable),
            meta(upgrade.program, AccountRole::Writable),
            meta(upgrade.buffer, AccountRole::Writable),
            meta(self.authority, AccountRole::Writable),
            meta(decoded(RENT_SYSVAR)?, AccountRole::Readonly),
            meta(decoded(CLOCK_SYSVAR)?, AccountRole::Readonly),
            meta(self.authority, AccountRole::ReadonlySigner),
        ];
        let loader_upgrade =
            Instruction { program: UPGRADEABLE_LOADER, accounts: loader_accounts, data: 3u32.to_le_bytes().to_vec() };

        let metadata = crate::commands::drift::metadata_address(&upgrade.program)?;
        let format = upgrade.idl_format;
        let set_data = Instruction {
            program: decoded(PROGRAM_METADATA)?,
            accounts: vec![
                meta(metadata, AccountRole::Writable),
                meta(self.authority, AccountRole::ReadonlySigner),
                meta(upgrade.idl_buffer, AccountRole::Readonly),
                meta(upgrade.program, AccountRole::Readonly),
                meta(program_data, AccountRole::Readonly),
            ],
            data: vec![SET_DATA, format.encoding, format.compression, format.format, DIRECT],
        };

        Ok(vec![loader_upgrade, set_data])
    }
}

fn exceeded(vault: &LandingVault, instructions: &[Instruction]) -> Result<Option<DoesNotFit>, String> {
    let transaction =
        VaultTransaction { multisig: &vault.multisig, index: vault.first_index, proposer: &vault.member, instructions };
    transaction.exceeded_limit()
}

/// `body` in order, in as few vault transactions as the v1 limits allow, each one after `prefix`.
fn vault_transaction_parts(
    vault: &LandingVault,
    prefix: &[Instruction],
    body: Vec<Instruction>,
) -> Result<Vec<Vec<Instruction>>, String> {
    body.into_iter().try_fold(Vec::<Vec<Instruction>>::new(), |mut parts, next| {
        let extended = parts.last().map(|last| [last.as_slice(), std::slice::from_ref(&next)].concat());

        match (extended, parts.last_mut()) {
            (Some(extended), Some(last)) if exceeded(vault, &extended)?.is_none() => *last = extended,
            _ => {
                let alone = [prefix, std::slice::from_ref(&next)].concat();
                if let Some(over) = exceeded(vault, &alone)? {
                    return Err(format!("one instruction alone is over a v1 limit: {}", describe(&over)));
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

fn parse_id(text: &str) -> Result<Id, String> {
    let (organization, name) = text.split_once('/').ok_or_else(|| format!("`{text}` is not <organization>/<name>"))?;

    Ok(Id { organization: organization.to_owned(), name: name.to_owned() })
}

#[cfg(test)]
mod tests;
