//! `check_direct_v1`, called at the top level as a verifier calls it. The direct op is a System
//! transfer whose implementation runs as a direct op. `from` signs as the authority. The principal
//! holds an own scope that admits `solana.org`. The step part comes from the planner.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::{wincode, Address, BORSH_CONFIG};
use anchor_v2_testing::{Keypair, Signer};
use bytemuck::bytes_of;
use intents_planner::{AccountMeta, IndexedInstructionsWriter, Instruction, Plan, PlanRequest};
use intents_program_testing::{definitions, prepare_request};
use intents_render::{bundle_text, RelayLine, StepText};
use intents_spec::registry::checks::check_direct_data;
use intents_spec::registry::labels::BookLimit;
use intents_spec::registry::scope::{ScopeGuardsV3, ScopeHeader, SCOPE_GUARDS_VERSION};
use intents_spec::{AccountRole, MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
use registry::RegistryError;

use crate::check_render::TEXT_DIFFERS;
use crate::client::system_program;
use crate::execute::{change_own_scope, single_plan, BundleAccounts, TestStep, Transfer};
use crate::intents::{guard_target, spec_address, system_transfer};
use crate::known_recipients::{book_of, label_of_kind, limit_to_book};
use crate::svm::{failure, funded, send_plan, Failure, SOL};
use crate::vector::own_scope;

const NOW: i64 = 1_700_000_000;
const RELAY_FEE: u64 = 5_000;
const AMOUNT: u64 = SOL;

/// The System transfer, with `"runs": "direct"`.
pub(crate) fn direct_transfer() -> &'static str {
    let direct = definitions::SYSTEM_TRANSFER.replacen("\"implements\"", "\"runs\": \"direct\",\n  \"implements\"", 1);

    Box::leak(direct.into_boxed_str())
}

pub(crate) struct Direct {
    pub(crate) setup: Transfer,
    principal: Keypair,
    authority: Address,
    amount: u64,
    /// The label book that the call names, whose labels the text prints.
    book: Option<Address>,
}

/// One call of `check_direct_v1`: the step, the calls that the caller runs, and the relay fee that
/// ends them.
pub(crate) struct DirectCall {
    step: TestStep,
    calls: Vec<Instruction>,
    relay_fee: Option<u64>,
    text: String,
}

impl Direct {
    /// The principal is `from` itself, as in System mode.
    pub(crate) fn new(implementation: &'static str) -> Self {
        Self::of(Transfer::new(implementation).unwrap())
    }

    fn of(mut setup: Transfer) -> Self {
        let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = NOW;
        setup.svm.set_sysvar(&clock);
        own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
        own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
        let authority = setup.from.pubkey();

        Self { principal: setup.from.insecure_clone(), authority, amount: AMOUNT, book: None, setup }
    }

    /// A principal other than `from`, as in Vector mode, where `from` is the Vector address.
    fn for_another_principal(implementation: &'static str) -> Self {
        Self::new(implementation).with_another_principal()
    }

    fn with_another_principal(mut self) -> Self {
        self.principal = funded(&mut self.setup.svm, SOL).unwrap();
        own_scope::create(&mut self.setup.svm, &self.setup.fee_payer, &self.principal.pubkey()).unwrap();

        self
    }

    fn step(&self) -> TestStep {
        let step = self.setup.step("system.token.transfer", &system_program(), self.amount).unwrap();

        TestStep {
            message_accounts: vec![spec_address(&self.setup.published.organization.address)],
            rent_cap: 0,
            ..step
        }
    }

    /// The transfer as the caller runs it, the relay transfer to the fee payer when there is a fee,
    /// and the text of both.
    pub(crate) fn call(&self, relay_fee: Option<u64>) -> DirectCall {
        let transfer = system_transfer(&self.setup.from.pubkey(), &self.setup.to.pubkey(), self.amount);
        let fee_payer = self.setup.fee_payer.pubkey();
        let relay = relay_fee.map(|lamports| relayed(&self.authority, &fee_payer, lamports));

        let calls = [transfer].into_iter().chain(relay).collect();

        DirectCall { step: self.step(), calls, relay_fee, text: self.text(relay_fee) }
    }

    /// The planner's plan of the direct transfer.
    pub(crate) fn planned(&self) -> Plan {
        let request = self.setup.intent("system.token.transfer", &system_program(), self.amount);
        let documents = self.setup.published.compile(&request, &self.setup.fee_payer.pubkey()).unwrap();
        let request = PlanRequest { labels: self.book.as_ref().map(spec_address), ..documents.request() };

        prepare_request(&self.setup.svm, &request, Vec::new()).unwrap()
    }

    fn text(&self, relay_fee: Option<u64>) -> String {
        let part = self.planned().intents[0].part.clone();
        let fee_payer = spec_address(&self.setup.fee_payer.pubkey());
        let relay = relay_fee.map(|lamports| RelayLine { lamports, recipient: &fee_payer });
        let window = MessageWindow::new(
            StatedTimes { issued_at: UnixSeconds(now()), expires_at: UnixSeconds(now() + 60) },
            Now(UnixSeconds(now())),
            MessageAge::DEFAULT,
        )
        .unwrap();
        let steps = [StepText { part: &part, rent: None }];

        bundle_text(&steps, relay, window).unwrap()
    }

    /// Calls `check_direct_v1` with the accounts of the step, the principal's scope, then the calls.
    fn check(&mut self, call: &DirectCall) -> Result<(), Failure> {
        let plan = self.check_plan(call)?;
        let returned = send_plan(&mut self.setup.svm, &plan, &[&self.setup.fee_payer])?.return_data.data;

        match returned == call.text.as_bytes() {
            true => Ok(()),
            false => Err(failure(format!("{TEXT_DIFFERS}: {:?}", String::from_utf8_lossy(&returned)))),
        }
    }

    /// The top-level call of `check_direct_v1` that [`Self::check`] sends.
    pub(crate) fn check_plan(&self, call: &DirectCall) -> Result<Plan, Failure> {
        let mut accounts = BundleAccounts::default();
        let step = accounts.positioned(&self.setup.svm, &call.step)?;
        let scope = spec_address(&own_scope::address(&self.principal.pubkey()));
        accounts.position(scope, AccountRole::Readonly)?;
        if let Some(book) = &self.book {
            accounts.position(spec_address(book), AccountRole::Readonly)?;
        }

        let first = accounts.0.iter().map(|meta| meta.address).collect();
        let writer =
            IndexedInstructionsWriter::new(first, call.calls.iter()).map_err(|error| failure(error.to_string()))?;

        let direct = registry::DirectArgs {
            step: step.args().core(),
            expires_at: now() + 60,
            issued_at: now(),
            relay_fee: call.relay_fee,
            book: self.book,
        };
        let direct =
            wincode::config::serialize(&direct, BORSH_CONFIG).map_err(|error| failure(format!("{error:?}")))?;
        let principal = spec_address(&self.principal.pubkey());
        let data = check_direct_data(&principal, &spec_address(&self.authority), &writer.bytes, &direct)
            .map_err(|error| failure(format!("{error:?}")))?;
        let readonly = |address: &intents_spec::Address| AccountMeta { address: *address, role: AccountRole::Readonly };
        let check = Instruction {
            program: spec_address(&registry::ID),
            accounts: writer.addresses.iter().map(readonly).collect(),
            data,
        };

        Ok(single_plan(spec_address(&self.setup.fee_payer.pubkey()), check))
    }

    /// Lists one guard in the principal's scope and binds it, as `ScopeUpdate::AddGuard` does.
    fn name_a_guard(&mut self) {
        own_scope::bind(&mut self.setup.svm, &self.principal.pubkey()).unwrap();
        self.list_a_guard();
    }

    fn list_a_guard(&mut self) {
        let address = own_scope::address(&self.principal.pubkey());
        let mut account = self.setup.svm.get_account(&address).unwrap();
        let mut guards = ScopeGuardsV3 { version: SCOPE_GUARDS_VERSION, count: 1, ..ScopeGuardsV3::NONE };
        guards.guards[0] = guard_target(&Address::new_from_array([7; 32]), &Address::new_from_array([8; 32]));
        let at = 8 + core::mem::offset_of!(ScopeHeader, guards);
        account.data[at..at + core::mem::size_of::<ScopeGuardsV3>()].copy_from_slice(bytes_of(&guards));
        self.setup.svm.set_account(address, account).unwrap();
    }
}

/// A System transfer of `lamports` from `from`, which signs, to `to`, which signs as the relayer.
fn relayed(from: &Address, to: &Address, lamports: u64) -> Instruction {
    let mut transfer = system_transfer(from, to, lamports);
    transfer.accounts[1].role = AccountRole::WritableSigner;

    transfer
}

fn now() -> u64 {
    u64::try_from(NOW).unwrap()
}

#[test]
fn check_direct_accepts_a_direct_transfer() {
    let mut direct = Direct::new(direct_transfer());
    let call = direct.call(None);

    direct.check(&call).unwrap();
}

/// The direct check reads the restrictions of the scope as `execute` does.
#[test]
fn check_direct_refuses_a_step_that_a_restriction_denies() {
    let mut direct = Direct::new(direct_transfer());
    let deny = registry::ScopeEntryArgs {
        rule: "interface:solana.org/token.transfer@^1".into(),
        limits: Vec::new(),
        interface: None,
        implementation: None,
        effect: 1,
    };
    let from = direct.setup.from.insecure_clone();
    change_own_scope(&mut direct.setup.svm, &from, registry::ScopeUpdate::Widen(vec![deny]), &[]).unwrap();
    let call = direct.call(None);

    let failed = direct.check(&call).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
}

/// The direct check reads the kind that an `in label book` limit names, as `execute` does.
#[test]
fn check_direct_reads_the_kind_of_a_label_book_limit() {
    let mut direct = Direct::new(direct_transfer());
    let from = direct.setup.from.insecure_clone();
    let to = direct.setup.to.pubkey();
    limit_to_book(&mut direct.setup, &from, BookLimit::Kind("wallet"));
    direct.book = Some(book_of(&from.pubkey()));

    label_of_kind(&mut direct.setup, &from, &to, "Bob", "mint");
    let call = direct.call(None);
    let refused = direct.check(&call).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");

    label_of_kind(&mut direct.setup, &from, &to, "Bob", "wallet");
    let call = direct.call(None);
    direct.check(&call).unwrap();
}

#[test]
fn check_direct_refuses_a_version_younger_than_the_minimum() {
    let mut direct = Direct::new(direct_transfer());
    let moments = crate::version_age::aged(&mut direct.setup);
    let call = direct.call(None);
    crate::version_age::approve_again(&mut direct.setup);

    let young = direct.check(&call).unwrap_err();
    assert!(young.is(RegistryError::VersionTooNew), "{young}");

    moments.old_enough.set(&mut direct.setup.svm);
    direct.check(&call).unwrap();
}

/// The authority signs every call for the principal, as a Vector address does for its system
/// wallet.
#[test]
fn check_direct_lets_the_authority_sign_for_another_principal() {
    let mut direct = Direct::for_another_principal(direct_transfer());
    let call = direct.call(None);

    direct.check(&call).unwrap();
}

#[test]
fn check_direct_refuses_a_signer_raise_on_another_account() {
    let mut direct = Direct::new(direct_transfer());
    let mut call = direct.call(None);
    call.calls[0].accounts[1].role = AccountRole::WritableSigner;

    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::DirectDiffers), "{failed}");
}

#[test]
fn check_direct_refuses_a_dropped_role() {
    let mut direct = Direct::new(direct_transfer());
    let mut call = direct.call(None);
    call.calls[0].accounts[1].role = AccountRole::Readonly;

    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::DirectDiffers), "{failed}");
}

#[test]
fn check_direct_refuses_another_program_or_data() {
    let mut direct = Direct::new(direct_transfer());
    let mut call = direct.call(None);
    call.calls[0] = system_transfer(&direct.setup.from.pubkey(), &direct.setup.to.pubkey(), AMOUNT + 1);
    let failed = direct.check(&call).unwrap_err();
    assert!(failed.is(RegistryError::DirectDiffers), "{failed}");

    let mut call = direct.call(None);
    call.calls[0].program = spec_address(&Keypair::new().pubkey());
    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::DirectDiffers), "{failed}");
}

#[test]
fn check_direct_refuses_an_execute_implementation() {
    let mut direct = Direct::new(definitions::SYSTEM_TRANSFER);
    let call = direct.call(None);

    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::NotDirect), "{failed}");
}

#[test]
fn execute_refuses_a_direct_implementation() {
    let mut setup = Transfer::new(direct_transfer()).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), AMOUNT).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::RunsDirect), "{failed}");
}

/// No hook runs for a direct op, so a guarded scope refuses one that writes an account of the
/// authority, as a guarded wallet's withdrawal does.
#[test]
fn check_direct_refuses_a_guarded_scope() {
    let mut direct = Direct::for_another_principal(direct_transfer());
    direct.name_a_guard();
    let call = direct.call(None);

    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::GuardedDirect), "{failed}");
}

/// Only a change that the scope authority signs adds a guard, and that change binds the scope. So an
/// unbound scope that names a guard is invalid.
#[test]
fn check_direct_refuses_an_unbound_scope_that_names_a_guard() {
    let mut direct = Direct::for_another_principal(direct_transfer());
    direct.list_a_guard();
    let call = direct.call(None);

    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::InvalidScope), "{failed}");
}

/// The build names the authority as a readonly signer, and the caller marks it writable, as a
/// Vector Passthrough does from the transaction's flags. The call runs with the authority writable,
/// so the guarded scope refuses it. The plan's simulation needs a writable sender, so the test
/// clears the flag in the published version after the plan.
#[test]
fn check_direct_refuses_a_guarded_write_that_only_the_supplied_role_makes() {
    let mut direct = Direct::new(direct_transfer());
    let call = direct.call(None);
    let [.., implementation_version] = call.step.fixed;
    let mut version = direct.setup.svm.get_account(&implementation_version).unwrap();
    let document = &version.data[intents_spec::VERSION_HEADER_LEN..];
    let from = &intents_spec::Implementation::parse(document).unwrap().accounts().unwrap()[0];
    assert!(from.writable() && from.signer());
    let at = core::ptr::from_ref(&from.flags).addr() - version.data.as_ptr().addr();
    version.data[at] &= !1;
    direct.setup.svm.set_account(implementation_version, version).unwrap();
    direct.check(&call).unwrap();

    direct.name_a_guard();
    let failed = direct.check(&call).unwrap_err();

    assert!(failed.is(RegistryError::GuardedDirect), "{failed}");
}

/// The transfer of nothing is from a declared new account, which neither key controls, so the guarded scope lets
/// it pass.
#[test]
fn a_guarded_scope_passes_a_direct_op_that_writes_no_account_of_the_principal() {
    let from = r#""name": "from", "type": "address", "signer": true"#;
    let created_sender = definitions::TOKEN_TRANSFER.replace(from, &format!(r#"{from}, "new": true"#));
    let setup = Transfer::of(created_sender.leak(), direct_transfer()).unwrap();
    let mut direct = Direct::of(setup).with_another_principal();
    direct.name_a_guard();
    direct.authority = Keypair::new().pubkey();
    direct.amount = 0;
    let mut emptied = direct.setup.svm.get_account(&direct.setup.from.pubkey()).unwrap();
    emptied.lamports = 0;
    direct.setup.svm.set_account(direct.setup.from.pubkey(), emptied).unwrap();
    let call = direct.call(None);

    direct.check(&call).unwrap();
}

#[test]
fn check_direct_checks_its_relay_transfer() {
    let mut direct = Direct::new(direct_transfer());
    let call = direct.call(Some(RELAY_FEE));
    direct.check(&call).unwrap();

    let fee_payer = direct.setup.fee_payer.pubkey();
    for wrong in [
        relayed(&direct.authority, &fee_payer, RELAY_FEE + 1),
        relayed(&direct.authority, &direct.authority, RELAY_FEE),
    ] {
        let mut call = direct.call(Some(RELAY_FEE));
        call.calls[1] = wrong;
        let failed = direct.check(&call).unwrap_err();

        assert!(failed.is(RegistryError::RelayFeeInvalid), "{failed}");
    }
}
