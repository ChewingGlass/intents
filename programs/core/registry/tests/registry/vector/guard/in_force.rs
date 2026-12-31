//! The guard actions signed by a vault whose own scope names the guard, so the guard's hooks run
//! around each of them in the registry's `execute`.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::guard::{Cap, GuardConfig};
use intents_spec::registry::scope::ScopeLock;
use intents_spec::wire::{Checked, PodU16};
use scope_guard::state::config_address;

use super::*;
use crate::fixture::Organization;
use crate::intents::{intent_text, publish_pair, Published};

const LIMIT_OUTFLOW: (&str, &str) = (
    include_str!("../../../../../../../definitions/solana.org/compiled/interfaces/guard/limitOutflow.json"),
    include_str!(
        "../../../../../../../definitions/solana.org/compiled/implementations/intents/guard/limitOutflow.json"
    ),
);

/// A guarded wallet whose system address is the authority of its scope, with `guard.limitOutflow`
/// published beside the SOL send.
struct OwnGuard {
    guarded: Guarded,
    limit_outflow: Published,
}

impl OwnGuard {
    fn new(sol_cap: u64) -> Result<Self, Failure> {
        let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER)?;
        guarded.set_rules(&[cap(Address::default(), sol_cap)], &[])?;
        let vault = guarded.setup.wallet.system_address();
        guarded.edit_header(|header| header.authority = intents_spec::Address(vault.to_bytes()))?;

        let organization = &guarded.setup.published.organization;
        let same = Organization {
            name: organization.name.clone(),
            address: organization.address,
            authority: organization.authority.insecure_clone(),
        };
        let limit_outflow = publish_pair(&mut guarded.setup.svm, same, LIMIT_OUTFLOW.0, LIMIT_OUTFLOW.1, true)?;

        Ok(Self { guarded, limit_outflow })
    }

    /// One `execute` of `guard.limitOutflow` for SOL, then a send of each of `sends`.
    fn limit_and_send(&mut self, lamports: u64, sends: &[u64]) -> Result<TransactionMetadata, Failure> {
        let setup = &mut self.guarded.setup;
        let vault = setup.wallet.system_address();
        let scope = self.guarded.scope.key;
        let inputs = format!(
            r#"{{"authority":"{vault}","scope":"{scope}","mint":"{}","amount":"{lamports}","windowSeconds":"20"}}"#,
            Address::default()
        );
        let text = intent_text("guard.limitOutflow", "intents.guard.limitOutflow", &inputs);
        let mut documents = vec![self.limit_outflow.compile(&text, &setup.payer.pubkey())?];
        for amount in sends {
            let send = setup.intent("system.token.transfer", vault, Address::default(), *amount);
            documents.push(setup.published.compile(&send, &setup.payer.pubkey())?);
        }

        let plan = setup.planned(&documents.iter().collect::<Vec<_>>(), None)?;
        let signed = setup.signed(&plan, None)?;

        send(&mut setup.svm, &signed, &[&setup.payer])
    }

    fn sol_cap(&self) -> u64 {
        let account = self.guarded.setup.svm.get_account(&config_address(&self.guarded.scope.key)).unwrap();
        let offset = intents_builder::stored::tail_offset::<scope_guard::state::ConfigV1>();
        let bytes: Vec<u8> = account.data.into_iter().skip(offset).collect();
        let config = GuardConfig::parse_stored(&bytes).unwrap();

        match config.cap(&intents_spec::Address::default()).unwrap() {
            Cap::Rule(rule) => rule.limit.get(),
            Cap::Nothing | Cap::Unlimited => 0,
        }
    }
}

impl Guarded {
    pub(crate) fn edit_header(
        &mut self,
        edit: impl FnOnce(&mut intents_spec::registry::scope::ScopeHeader),
    ) -> Result<(), Failure> {
        let scope = self.scope.key;
        let mut account = self.setup.svm.get_account(&scope).ok_or_else(|| failure("missing scope".into()))?;
        let header = intents_spec::account_fixed_mut(&mut account.data).ok_or_else(|| failure("short scope".into()))?;
        edit(header);

        self.setup.svm.set_account(scope, account).map_err(|error| failure(format!("{error:?}")))
    }
}

#[test]
fn a_vault_lowers_the_cap_of_its_own_guard_in_force() {
    for (lock, delay_hours) in [(ScopeLock::Editable, 0), (ScopeLock::Editable, 24), (ScopeLock::NarrowOnly, 0)] {
        let mut own = OwnGuard::new(3 * SOL).unwrap();
        own.guarded
            .edit_header(|header| {
                header.lock = Checked::new(lock);
                header.loosen_delay_hours = PodU16::new(delay_hours);
            })
            .unwrap();

        own.limit_and_send(2 * SOL, &[]).unwrap();
        assert_eq!(own.sol_cap(), 2 * SOL);
    }
}

#[test]
fn a_raise_of_a_guard_in_force_applies_only_where_the_lock_lets_it() {
    let mut own = OwnGuard::new(SOL).unwrap();
    own.limit_and_send(2 * SOL, &[]).unwrap();
    assert_eq!(own.sol_cap(), 2 * SOL);

    for (lock, delay_hours) in [(ScopeLock::Editable, 24), (ScopeLock::NarrowOnly, 0)] {
        let mut own = OwnGuard::new(SOL).unwrap();
        own.guarded
            .edit_header(|header| {
                header.lock = Checked::new(lock);
                header.loosen_delay_hours = PodU16::new(delay_hours);
            })
            .unwrap();

        let refused = own.limit_and_send(2 * SOL, &[]).unwrap_err();
        assert!(refused.is(scope_guard::GuardError::ScopeLocked), "{refused}");
    }
}

/// The first step lowers the cap, and the second step's send meets the lower cap.
#[test]
fn a_send_after_a_lowered_cap_in_one_execute_meets_the_lower_cap() {
    let mut own = OwnGuard::new(3 * SOL).unwrap();
    let refused = own.limit_and_send(SOL, &[2 * SOL]).unwrap_err();
    assert!(refused.is(scope_guard::GuardError::SpendLimit), "{refused}");

    own.limit_and_send(SOL, &[500_000_000]).unwrap();
    assert_eq!(own.sol_cap(), SOL);
}
