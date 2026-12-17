//! The multisig proposals of a staged landing ([`super::landing`]). Each phase is one Squads vault
//! transaction, signed by the vault, at consecutive transaction indexes. The writer sends the buffer
//! writes of the stage before the stage executes. Transaction 1 holds the program upgrade when the
//! landing names a buffer. The IDL write is not part of it.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use intents_client::json::base58;
use intents_compiler::{parse_version, Id};
use intents_planner::{AccountMeta, Instruction};
use intents_registry_client::{self as registry, RegistryInstruction, UPGRADEABLE_LOADER};
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Address};
use intents_squads::VaultTransaction;

use super::landing::Change;
use super::{implemented_index, implemented_version, index_of, place, Document, StepSigner, Sync};
use crate::registry::instruction;

const RENT_SYSVAR: &str = "SysvarRent111111111111111111111111111111111";
const CLOCK_SYSVAR: &str = "SysvarC1ock11111111111111111111111111111111";

/// The multisig whose vault is the registry authority, and the member who proposes.
pub struct LandingVault {
    pub multisig: Address,
    pub member: Address,
    /// The transaction index of the stage. The flips take the next two.
    pub first_index: u64,
    pub upgrade: Option<ProgramUpgrade>,
}

/// A loader-v3 upgrade of `program` from `buffer`, with the vault as its upgrade authority.
pub struct ProgramUpgrade {
    pub program: Address,
    pub buffer: Address,
}

pub struct Phase {
    pub name: &'static str,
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
        let phases = self.phases.iter().map(|each| (each.name.to_owned(), phase(each)));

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
    /// The buffer writes and the three vault transactions of the landing of `changes`. The sync's
    /// authority is the vault.
    pub fn landing_proposals(&self, changes: &[Change], vault: &LandingVault) -> Result<LandingProposals, String> {
        let policies: BTreeSet<&str> = changes
            .iter()
            .filter(|change| change.approved_by_us())
            .filter_map(|change| change.interface.as_deref())
            .collect();
        let policy = |on: bool| -> Result<Vec<RegistryInstruction>, String> {
            policies.iter().map(|interface| self.policy(interface, on)).collect()
        };

        let mut writes = Vec::new();
        let mut stage = policy(false)?;
        for change in changes {
            let published = self.publication(change)?;
            writes.extend(published.writes);
            stage.extend(published.publish);
        }

        let upgrade = vault.upgrade.as_ref().map(|upgrade| self.upgrade(upgrade)).transpose()?;
        let close = changes.iter().map(|change| self.close(change)).collect::<Result<Vec<_>, String>>()?;
        let open = changes.iter().map(|change| self.open(change)).collect::<Result<Vec<_>, String>>()?;

        let registry_only = |list: Vec<RegistryInstruction>| list.iter().map(instruction).collect::<Vec<_>>();
        let first: Vec<Instruction> = upgrade.into_iter().chain(registry_only(close.concat())).collect();
        let second = registry_only([open.concat(), policy(true)?].concat());
        let named = [("stage", registry_only(stage)), ("transaction1", first), ("transaction2", second)];
        let phases = named
            .into_iter()
            .zip(vault.first_index..)
            .map(|((name, inner), index)| self.phase(vault, name, index, inner))
            .collect::<Result<Vec<_>, String>>()?;

        Ok(LandingProposals { writes: writes.iter().map(instruction).collect(), phases })
    }

    fn phase(
        &self,
        vault: &LandingVault,
        name: &'static str,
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

    /// Transaction 1: refuse the old head of a changed implementation.
    fn close(&self, change: &Change) -> Result<Vec<RegistryInstruction>, String> {
        let (Some(interface), Some(head)) = (change.interface.as_deref(), change.head.as_deref()) else {
            return Ok(Vec::new());
        };

        let id = parse_id(&change.id)?;
        let head = parse_version(head).map_err(|error| error.to_string())?;
        let next = parse_version(&change.next).map_err(|error| error.to_string())?;
        let index = index_of(DocumentKind::Implementation, &id)?;

        match change.approved_by_us() {
            true => Ok(vec![self.approval_of(interface, &id)?.unapprove(&self.authority, Some(&head))]),
            false => {
                let version_account = place(DocumentKind::Implementation, &id, &head)?.version;
                let indexed = self.change(&id, index);
                Ok(vec![indexed.set_head(&next), indexed.remove(&head, &version_account, &self.authority)])
            }
        }
    }

    /// Transaction 2: move the head of a changed implementation that we approve, and approve it.
    fn open(&self, change: &Change) -> Result<Vec<RegistryInstruction>, String> {
        let Some(interface) = change.interface.as_deref().filter(|_| change.approved_by_us()) else {
            return Ok(Vec::new());
        };

        let id = parse_id(&change.id)?;
        let next = parse_version(&change.next).map_err(|error| error.to_string())?;
        let index = index_of(DocumentKind::Implementation, &id)?;

        Ok(vec![
            self.change(&id, index).set_head(&next),
            self.approval_of(interface, &id)?.approve(&self.authority, &next),
        ])
    }

    fn approval_of(&self, interface: &str, implementation: &Id) -> Result<registry::Approval, String> {
        let interface = parse_id(interface)?;

        self.approval(&interface, &index_of(DocumentKind::Interface, &interface)?, implementation)
    }

    /// `Upgrade` of the upgradeable loader: program data, program, buffer, spill, rent, clock, and
    /// the upgrade authority.
    fn upgrade(&self, upgrade: &ProgramUpgrade) -> Result<Instruction, String> {
        let program_data =
            registry::builder_program_data_address(&upgrade.program).map_err(|error| error.to_string())?;
        let sysvar = |text: &str| intents_client::json::from_base58(text).ok_or("a sysvar address does not decode");
        let meta = |address: Address, role: AccountRole| AccountMeta { address, role };
        let accounts = vec![
            meta(program_data, AccountRole::Writable),
            meta(upgrade.program, AccountRole::Writable),
            meta(upgrade.buffer, AccountRole::Writable),
            meta(self.authority, AccountRole::Writable),
            meta(sysvar(RENT_SYSVAR)?, AccountRole::Readonly),
            meta(sysvar(CLOCK_SYSVAR)?, AccountRole::Readonly),
            meta(self.authority, AccountRole::ReadonlySigner),
        ];

        Ok(Instruction { program: UPGRADEABLE_LOADER, accounts, data: 3u32.to_le_bytes().to_vec() })
    }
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
