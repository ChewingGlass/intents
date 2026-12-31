//! The `solana.org/intents.scope.*` changes, each signed by a Vector wallet's owner as an
//! intent. The wallet's system address creates a scope, or is the authority of one that the payer
//! created.

use anchor_lang::InstructionData;
use intents_spec::registry::labels::BookLimit;
use intents_spec::registry::scope::{
    GuardTarget, Scope, ScopeGuardsV1, ScopeHeader, ScopeLock, ScopeOp, MAX_GUARDS, SCOPE_SEED,
};
use registry::instruction as ix;
use registry::{CreateScopeArgs, ScopeEntryArgs};

use crate::intents::{catalog, intent_text, report};

use super::text_length::LEDGER_TEXT_BUDGET;
use super::*;

const CAPPED: &str =
    "interface:solana.org/token.transfer@^1 where amount <= 1.5 and mint == 11111111111111111111111111111111";

const WAITS_FOR_A_SECOND_SIGNATURE: &str = "under a loosening delay, this change replaces any waiting one and needs a \
     second signature after the delay";

macro_rules! scope_definitions {
    ($name:literal) => {
        (
            include_str!(concat!(
                "../../../../../../definitions/solana.org/compiled/interfaces/scope/",
                $name,
                ".json"
            )),
            include_str!(concat!(
                "../../../../../../definitions/solana.org/compiled/implementations/intents/scope/",
                $name,
                ".json"
            )),
        )
    };
}

/// A Vector wallet that can sign `scope.<action>`, and the `token.transfer` interface version,
/// which a limit names.
pub(super) struct ScopeChanges {
    pub(super) setup: Setup,
    token_transfer: Address,
    /// The compute units of the last transaction that `run_named` sent.
    pub(super) last_units: u64,
}

impl ScopeChanges {
    pub(super) fn new(definitions: (&'static str, &'static str)) -> Result<Self, Failure> {
        let mut setup = Setup::for_definition(definitions.0, definitions.1)?;
        let mut catalog = catalog(&setup.published.organization);
        let compiled = catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
        let (name, bytes) = (compiled.id.name.clone(), compiled.bytes.clone());
        let token_transfer = setup.published.organization.publish_head(&mut setup.svm, &name, &bytes)?;
        let vault = setup.wallet.system_address();
        setup.svm.airdrop(&vault, SOL).map_err(|error| failure(format!("{error:?}")))?;

        Ok(Self { setup, token_transfer, last_units: 0 })
    }

    /// Publishes the head of the interface `document`, so an entry can limit it.
    pub(super) fn publish_interface(&mut self, document: &str) -> Result<Address, Failure> {
        let mut catalog = catalog(&self.setup.published.organization);
        let compiled = catalog.compile_interface(document).map_err(report)?;
        let (name, bytes) = (compiled.id.name.clone(), compiled.bytes.clone());

        self.setup.published.organization.publish_head(&mut self.setup.svm, &name, &bytes)
    }

    pub(super) fn vault(&self) -> Address {
        self.setup.wallet.system_address()
    }

    /// Plans, signs and sends `scope.<action>`. Returns the signed text.
    fn run(&mut self, action: &str, inputs: &str) -> Result<String, Failure> {
        self.run_named(&format!("scope.{action}"), inputs)
    }

    /// Plans, signs and sends the interface `name` with its implementation `intents.<name>`.
    pub(super) fn run_named(&mut self, name: &str, inputs: &str) -> Result<String, Failure> {
        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot.saturating_add(1));
        let request = intent_text(name, &format!("intents.{name}"), inputs);
        let documents = self.setup.published.compile(&request, &self.setup.payer.pubkey())?;
        let plan = self.setup.planned(&[&documents], None)?;
        let statement = self.setup.prepare(&plan, None)?;
        let text = statement.text.clone();
        assert!(text.len() <= LEDGER_TEXT_BUDGET, "{} bytes: {text}", text.len());
        let signature = self.setup.owner.sign_message(text.as_bytes());
        let transaction = statement.instructions(signature.as_ref(), None)?;
        let sent = send(&mut self.setup.svm, &transaction, &[&self.setup.payer])?;
        self.last_units = sent.compute_units_consumed;

        Ok(text)
    }

    /// A scope of the payer, index 0, whose authority is the wallet's system address.
    pub(super) fn payer_scope(&mut self, entries: Vec<ScopeEntryArgs>) -> Result<Address, Failure> {
        let creator = self.setup.payer.pubkey();
        let scope = Address::find_program_address(&[SCOPE_SEED, creator.as_ref(), &[0, 0]], &registry::ID).0;
        let args = CreateScopeArgs {
            index: 0,
            authority: self.vault(),
            lock: u8::from(ScopeLock::Editable),
            maximum_age: 300,
            entries,
        };
        let instruction = Instruction {
            program_id: registry::ID,
            accounts: vec![
                AccountMeta::new(creator, true),
                AccountMeta::new(scope, false),
                AccountMeta::new_readonly(Address::default(), false),
                AccountMeta::new_readonly(self.token_transfer, false),
            ],
            data: ix::ScopeCreate { args }.data(),
        };
        send(&mut self.setup.svm, &[instruction], &[&self.setup.payer])?;

        Ok(scope)
    }

    /// Writes a change of the scope's header straight into its account.
    pub(super) fn edit_header(&mut self, scope: &Address, edit: impl FnOnce(&mut ScopeHeader)) -> Result<(), Failure> {
        let mut account = self.setup.svm.get_account(scope).ok_or_else(|| failure("missing scope".into()))?;
        let header = intents_spec::account_fixed_mut(&mut account.data).ok_or_else(|| failure("short scope".into()))?;
        edit(header);

        self.setup.svm.set_account(*scope, account).map_err(|error| failure(format!("{error:?}")))
    }

    pub(super) fn stored(&self, scope: &Address) -> Result<StoredScope, Failure> {
        let data = self.setup.svm.get_account(scope).ok_or_else(|| failure("missing scope".into()))?.data;
        let parsed = Scope::parse(&data).map_err(|error| failure(format!("{error:?}")))?;
        let rules = parsed.entries.iter().map(|entry| entry.rule().map(str::to_owned)).collect::<Result<_, _>>();

        Ok(StoredScope {
            header: *parsed.header,
            rules: rules.map_err(|error| failure(format!("{error:?}")))?,
            limit_values: parsed
                .entries
                .iter()
                .flat_map(|entry| entry.limits().unwrap_or_default().to_vec())
                .map(|l| l.value)
                .collect(),
        })
    }
}

pub(super) struct StoredScope {
    pub(super) header: intents_spec::registry::scope::ScopeHeader,
    pub(super) rules: Vec<String>,
    pub(super) limit_values: Vec<[u8; 32]>,
}

pub(super) fn rule_entry(rule: &str) -> ScopeEntryArgs {
    ScopeEntryArgs { rule: rule.into(), limits: vec![], interface: None, implementation: None, effect: 0 }
}

pub(super) fn amount(lamports: u64) -> [u8; 32] {
    let mut value = [0; 32];
    value[..8].copy_from_slice(&lamports.to_le_bytes());
    value
}

#[test]
fn create_makes_the_signed_scope_of_the_system_address() {
    let mut changes = ScopeChanges::new(scope_definitions!("create")).unwrap();
    let vault = changes.vault();
    let inputs = format!(r#"{{"creator":"{vault}","index":"3","entries":["org:solana.org","{CAPPED}"]}}"#);
    let text = changes.run("create", &inputs).unwrap();

    assert!(text.contains(&format!("create scope 3 of {vault} with authority {vault}, lock editable")), "{text}");
    assert!(text.contains("org:solana.org") && text.contains("amount <= 1.5 and mint =="), "{text}");
    let scope = Address::find_program_address(&[SCOPE_SEED, vault.as_ref(), &[3, 0]], &registry::ID).0;
    let stored = changes.stored(&scope).unwrap();
    assert_eq!(stored.header.authority.0, vault.to_bytes());
    assert_eq!(stored.header.maximum_age.get(), 300);
    assert_eq!(stored.rules.len(), 2);
    assert!(stored.limit_values.contains(&amount(1_500_000_000)));
}

#[test]
fn widen_adds_an_amount_limit_in_its_mints_decimals_and_refuses_another_spelling() {
    let mut changes = ScopeChanges::new(scope_definitions!("widen")).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
    let vault = changes.vault();
    let spelled = CAPPED.replace("1.5", "1.50");
    let refused =
        changes.run("widen", &format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{spelled}"]}}"#));
    assert!(refused.unwrap_err().to_string().contains("badScopeLimit"));

    let text = changes
        .run("widen", &format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{CAPPED}"]}}"#))
        .unwrap();
    assert!(text.contains(&format!(r#"add entries to scope {scope} as {vault}: "{CAPPED}"; pay at most"#)), "{text}");
    assert!(text.contains("pay at most 0.05 SOL of rent"), "{text}");
    let stored = changes.stored(&scope).unwrap();
    assert_eq!(stored.rules.len(), 2);
    assert_eq!(stored.limit_values, vec![amount(1_500_000_000), [0; 32]]);
}

/// `as <kind>` stores the bytes of the kind as the limit's value. A limit without a kind, or with a
/// kind that `check_kind` refuses, does not build.
#[test]
fn widen_adds_a_limit_to_one_kind_of_the_label_book() {
    let mut changes = ScopeChanges::new(scope_definitions!("widen")).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
    let vault = changes.vault();
    let known = "interface:solana.org/token.transfer@^1 where to in label book as wallet";
    let text =
        changes.run("widen", &format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{known}"]}}"#)).unwrap();

    assert!(text.contains(&format!(r#"add entries to scope {scope} as {vault}: "{known}""#)), "{text}");
    let data = changes.setup.svm.get_account(&scope).unwrap().data;
    let stored = Scope::parse(&data).unwrap();
    let limits: Vec<_> = stored.entries.iter().flat_map(|entry| entry.limits().unwrap().to_vec()).collect();
    assert_eq!(limits.iter().map(|limit| limit.op()).collect::<Vec<_>>(), [Ok(ScopeOp::InLabelBook)]);
    let wallet = BookLimit("wallet").value().unwrap();
    assert_eq!(changes.stored(&scope).unwrap().limit_values, vec![wallet]);

    let bare = known.replace(" as wallet", "");
    let refused = changes.run("widen", &format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{bare}"]}}"#));
    assert!(refused.unwrap_err().to_string().contains("noLabelKind"));

    let upper = known.replace("as wallet", "as Wallet");
    let refused =
        changes.run("widen", &format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{upper}"]}}"#));
    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn narrow_removes_every_entry_of_a_rule_and_tightens_a_limit() {
    let mut changes = ScopeChanges::new(scope_definitions!("narrow")).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("org:solana.org")]).unwrap();
    let vault = changes.vault();
    let remove = format!(r#"{{"authority":"{vault}","scope":"{scope}","remove":["org:solana.org"]}}"#);
    let text = changes.run("narrow", &remove).unwrap();

    assert!(text.contains(r#"remove "org:solana.org"; replace the limits of none"#), "{text}");
    assert!(changes.stored(&scope).unwrap().rules.is_empty());
    let missing = changes.run("narrow", &remove).unwrap_err();
    assert!(missing.to_string().contains("noScopeEntry"), "{missing}");
}

#[test]
fn narrow_replaces_the_limits_of_an_entry_with_stricter_ones() {
    let mut changes = ScopeChanges::new(scope_definitions!("narrow")).unwrap();
    let mut capped = super::scope::capped(2 * SOL);
    capped.limits.sort_by_key(|limit| limit.input);
    let scope = changes.payer_scope(vec![capped]).unwrap();
    let vault = changes.vault();
    let replace = format!(r#"{{"authority":"{vault}","scope":"{scope}","replace":["{CAPPED}"]}}"#);
    let text = changes.run("narrow", &replace).unwrap();

    assert!(text.contains(&format!(r#"replace the limits of "{CAPPED}""#)), "{text}");
    assert!(changes.stored(&scope).unwrap().limit_values.contains(&amount(1_500_000_000)));
}

#[test]
fn set_lock_moves_the_lock_and_names_the_lock_that_it_replaces() {
    let mut changes = ScopeChanges::new(scope_definitions!("setLock")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let text =
        changes.run("setLock", &format!(r#"{{"authority":"{vault}","scope":"{scope}","lock":"narrowOnly"}}"#)).unwrap();

    assert!(
        text.contains(&format!(
            "set lock of scope {scope} to narrowOnly as {vault}, in place of editable; this cannot be undone"
        )),
        "{text}"
    );
    assert_eq!(changes.stored(&scope).unwrap().header.lock(), Ok(ScopeLock::NarrowOnly));
    let refused = changes.run("setLock", &format!(r#"{{"authority":"{vault}","scope":"{scope}","lock":"open"}}"#));
    assert!(refused.unwrap_err().to_string().contains("badScopeLock"));
}

#[test]
fn set_max_message_age_names_the_age_that_it_replaces() {
    let mut changes = ScopeChanges::new(scope_definitions!("setMaxMessageAge")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let text = changes
        .run("setMaxMessageAge", &format!(r#"{{"authority":"{vault}","scope":"{scope}","seconds":"120"}}"#))
        .unwrap();

    assert!(text.contains("120 seconds after it is issued") && text.contains("in place of 300 seconds"), "{text}");
    assert!(text.contains("an older message cannot run"), "{text}");
    assert!(text.contains("a longer expiry replaces any waiting change and needs a second signature"), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.maximum_age.get(), 120);
}

#[test]
fn set_minimum_version_age_names_the_minimum_that_it_replaces() {
    let mut changes = ScopeChanges::new(scope_definitions!("setMinimumVersionAge")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","seconds":"86400","builderSlots":"216000"}}"#);
    let text = changes.run("setMinimumVersionAge", &inputs).unwrap();

    assert!(text.contains("to 86400 seconds and a builder deploy to 216000 slots"), "{text}");
    assert!(text.contains(r#"in place of "0 seconds and 0 builder slots""#), "{text}");
    assert!(text.contains("a shorter age replaces any waiting change and needs a second signature"), "{text}");
    let header = changes.stored(&scope).unwrap().header;
    assert_eq!([header.minimum_version_age_seconds.get(), header.minimum_builder_age_slots.get()], [86_400, 216_000]);
}

#[test]
fn add_guard_names_the_guards_that_it_adds_to() {
    let mut changes = ScopeChanges::new(scope_definitions!("addGuard")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let [first, second] = [unique_guard(), unique_guard()];
    let text = changes.run("addGuard", &guard_inputs(&vault, &scope, &first)).unwrap();
    assert!(text.contains(r#"in addition to "no guard""#), "{text}");

    let text = changes.run("addGuard", &guard_inputs(&vault, &scope, &second)).unwrap();
    assert!(text.contains(&format!(r#"in addition to "{}""#, guard_text(&first))), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.guards(), Ok(&[first, second][..]));
}

#[test]
fn remove_guard_keeps_the_other_guards_in_order() {
    let mut changes = ScopeChanges::new(scope_definitions!("removeGuard")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let targets: [GuardTarget; MAX_GUARDS] = std::array::from_fn(|_| unique_guard());
    changes
        .edit_header(&scope, |header| {
            header.guards =
                targets.iter().try_fold(ScopeGuardsV1::NONE, |guards, target| guards.with_added(*target)).unwrap();
        })
        .unwrap();
    let program = Address::new_from_array(targets[0].program.0);
    let text = changes
        .run("removeGuard", &format!(r#"{{"authority":"{vault}","scope":"{scope}","program":"{program}"}}"#))
        .unwrap();

    let listed = targets.iter().map(guard_text).collect::<Vec<_>>().join(", ");
    assert!(text.contains(&format!(r#"; before the change, the scope has "{listed}";"#)), "{text}");
    assert!(text.contains(WAITS_FOR_A_SECOND_SIGNATURE), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.guards(), Ok(&targets[1..]));
}

#[test]
fn follow_names_the_scope_that_it_replaces() {
    let mut changes = ScopeChanges::new(scope_definitions!("follow")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let followed = Address::new_unique();
    let account = changes.setup.svm.get_account(&scope).unwrap();
    changes.setup.svm.set_account(followed, account).unwrap();
    let text = changes
        .run("follow", &format!(r#"{{"authority":"{vault}","scope":"{scope}","follows":"{followed}"}}"#))
        .unwrap();

    assert!(text.contains(&format!("to follow {followed}")) && text.contains(r#"in place of "no scope""#), "{text}");
    assert!(text.contains(WAITS_FOR_A_SECOND_SIGNATURE), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.follows(), Some(spec_address(&followed)));
    let text = changes.run("follow", &format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#)).unwrap();
    assert!(text.contains(&format!("to follow none as {vault}, in place of {followed}")), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.follows(), None);
}

/// The scope that governs the wallet when the transaction starts is the one that `execute` names, so
/// the accounts of a follow do not name the followed scope, and those of a leave do.
#[test]
fn a_wallet_follows_a_scope_with_its_own_scope_and_leaves_it() {
    let mut changes = ScopeChanges::new(scope_definitions!("follow")).unwrap();
    let followed = changes.payer_scope(vec![rule_entry("org:solana.org")]).unwrap();
    let vault = changes.vault();
    let own = own_scope::address(&vault);

    changes.run("follow", &format!(r#"{{"authority":"{vault}","scope":"{own}","follows":"{followed}"}}"#)).unwrap();
    assert_eq!(changes.stored(&own).unwrap().header.follows(), Some(spec_address(&followed)));

    changes.run("follow", &format!(r#"{{"authority":"{vault}","scope":"{own}"}}"#)).unwrap();
    assert_eq!(changes.stored(&own).unwrap().header.follows(), None);
}

/// The `scope.widen` definitions, which other tests compare with.
pub(super) fn widen_definitions() -> (&'static str, &'static str) {
    scope_definitions!("widen")
}

fn unique_guard() -> GuardTarget {
    crate::intents::guard_target(&Address::new_unique(), &Address::new_unique())
}

fn guard_inputs(vault: &Address, scope: &Address, guard: &GuardTarget) -> String {
    let [program, config] = [guard.program, guard.config].map(|address| Address::new_from_array(address.0));

    format!(r#"{{"authority":"{vault}","scope":"{scope}","program":"{program}","config":"{config}"}}"#)
}

fn guard_text(guard: &GuardTarget) -> String {
    let [program, config] = [guard.program, guard.config].map(|address| Address::new_from_array(address.0));

    format!("guard {program} (config {config})")
}

#[test]
fn set_authority_hands_the_scope_to_the_new_authority() {
    let mut changes = ScopeChanges::new(scope_definitions!("setAuthority")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let next = Address::new_unique();
    let text = changes
        .run("setAuthority", &format!(r#"{{"authority":"{vault}","scope":"{scope}","newAuthority":"{next}"}}"#))
        .unwrap();

    assert!(text.contains(&format!("to {next} as {vault}, in place of {vault}")), "{text}");
    assert!(text.contains("only the new authority can then change the scope"), "{text}");
    assert!(text.contains(WAITS_FOR_A_SECOND_SIGNATURE), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.authority.0, next.to_bytes());
}

#[test]
fn set_loosen_delay_lengthens_at_once_and_a_shorter_delay_waits() {
    let mut changes = ScopeChanges::new(scope_definitions!("setLoosenDelay")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let delay = |hours: u16| format!(r#"{{"authority":"{vault}","scope":"{scope}","hours":"{hours}"}}"#);
    let text = changes.run("setLoosenDelay", &delay(24)).unwrap();

    assert!(text.contains("to 24 hours") && text.contains("in place of 0 hours"), "{text}");
    assert!(text.contains("this cancels any other waiting change"), "{text}");
    assert!(text.contains("a shorter delay needs a second signature after the old delay"), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.loosen_delay_hours.get(), 24);
    changes.run("setLoosenDelay", &delay(1)).unwrap();
    assert_eq!(changes.stored(&scope).unwrap().header.loosen_delay_hours.get(), 24);
    let early = changes.run("setLoosenDelay", &delay(1)).unwrap_err();
    assert!(early.is(registry::RegistryError::ScopeChangeNotReady), "{early}");
}

#[test]
fn cancel_change_clears_the_pending_change() {
    let mut changes = ScopeChanges::new(scope_definitions!("cancelChange")).unwrap();
    let scope = changes.payer_scope(vec![]).unwrap();
    let vault = changes.vault();
    let pending = own_scope::pending(&scope);
    let discriminator = <registry::state::scope_change::ScopeChangeV1 as anchor_lang::Discriminator>::DISCRIMINATOR;
    let waiting = [discriminator, &[1], &[0; 7], &[9; 32], &[0; 8]].concat();
    let account =
        solana_account::Account { lamports: SOL, data: waiting, owner: registry::ID, executable: false, rent_epoch: 0 };
    changes.setup.svm.set_account(pending, account).unwrap();

    let text = changes.run("cancelChange", &format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#)).unwrap();
    assert!(
        text.contains(&format!(
            "cancel the change of scope {scope} that waits for the loosening delay as {vault}: \
         the last recorded loosening or new authority"
        )),
        "{text}"
    );
    let data = changes.setup.svm.get_account(&pending).unwrap().data;
    assert_eq!(data.get(16..48), Some(&[0; 32][..]));
}

const CONTACTS_ONLY: &str = "limit:interface:solana.org/token.transfer@^1 where to in label book as wallet";
const SWAP_DENIED: &str = "deny:interface:solana.org/token.swap@^1";

/// A narrow names a restriction by the text that added it. A removed restriction loosens the scope,
/// so it waits for the delay. The signed text holds a fixed issue time, so the test clears the delay
/// in place of a wait.
#[test]
fn narrow_removes_a_restriction_by_its_text_and_waits_for_the_delay() {
    use super::scope_restrictions::{restriction, to_in_label_book};

    let mut changes = ScopeChanges::new(scope_definitions!("narrow")).unwrap();
    let contacts = restriction(super::scope::entry("interface:solana.org/token.transfer@^1", vec![to_in_label_book()]));
    let deny = restriction(rule_entry("interface:solana.org/token.swap@^1"));
    let scope = changes.payer_scope(vec![rule_entry("org:solana.org"), contacts, deny]).unwrap();
    let vault = changes.vault();
    changes.edit_header(&scope, |header| header.loosen_delay_hours = intents_spec::wire::PodU16::new(24)).unwrap();

    let allow_only =
        format!(r#"{{"authority":"{vault}","scope":"{scope}","remove":["interface:solana.org/token.transfer@^1"]}}"#);
    let missing = changes.run("narrow", &allow_only).unwrap_err();
    assert!(missing.to_string().contains("noScopeEntry"), "{missing}");

    let remove = format!(r#"{{"authority":"{vault}","scope":"{scope}","remove":["{CONTACTS_ONLY}","{SWAP_DENIED}"]}}"#);
    let text = changes.run("narrow", &remove).unwrap();
    assert!(text.contains(&format!(r#"remove "{CONTACTS_ONLY}", "{SWAP_DENIED}""#)), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().rules.len(), 3);
    let early = changes.run("narrow", &remove).unwrap_err();
    assert!(early.is(registry::RegistryError::ScopeChangeNotReady), "{early}");

    changes.edit_header(&scope, |header| header.loosen_delay_hours = intents_spec::wire::PodU16::new(0)).unwrap();
    changes.run("narrow", &remove).unwrap();
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.org"]);
}

/// The change that keeps every send of a default scope to the contacts: one restriction for each
/// solana.org interface that pays a `to` address. It fits the builder's result and the signed text.
/// A change whose built result passes the return data is refused before anything is signed.
#[test]
fn the_contacts_restriction_of_every_send_fits_one_widen() {
    let mut changes = ScopeChanges::new(scope_definitions!("widen")).unwrap();
    for document in [
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/mint.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/netPayment.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/payment.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/paymentAll.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/transferAll.json"),
    ] {
        changes.publish_interface(document).unwrap();
    }

    let scope = changes.payer_scope(vec![rule_entry("org:solana.org")]).unwrap();
    let vault = changes.vault();
    let sends = ["mint", "netPayment", "payment", "paymentAll", "transfer", "transferAll"];
    let entries: Vec<String> = sends
        .iter()
        .map(|name| format!("limit:interface:solana.org/token.{name}@^1 where to in label book as wallet"))
        .collect();
    let inputs = serde_json::json!({ "authority": vault.to_string(), "scope": scope.to_string(), "entries": entries });
    let text = changes.run("widen", &inputs.to_string()).unwrap();

    let stored = changes.setup.svm.get_account(&scope).unwrap().data;
    let restrictions = Scope::parse(&stored).unwrap().entries.iter().filter(|entry| !entry.allows()).count();
    assert_eq!(restrictions, sends.len());
    println!("MEASURE contacts restriction of six sends: {} text bytes, {} CU", text.len(), changes.last_units);

    let more: Vec<String> = sends
        .iter()
        .map(|name| {
            format!("limit:interface:solana.org/token.{name}@^1 where to in label book as wallet and to == {vault}")
        })
        .collect();
    let inputs = serde_json::json!({ "authority": vault.to_string(), "scope": scope.to_string(), "entries": more });
    let refused = changes.run("widen", &inputs.to_string()).unwrap_err();
    assert!(refused.to_string().contains("ResultTooLarge"), "{refused}");
}

/// A removal names a restriction by its stored hash when the text cannot compile again, here
/// because its mint account does not exist and the build asks for it in every round. That form
/// reads no interface and no mint.
#[test]
fn narrow_removes_a_restriction_by_its_hash_when_its_mint_is_gone() {
    use super::scope_restrictions::restriction;

    let mut changes = ScopeChanges::new(scope_definitions!("narrow")).unwrap();
    let gone = Address::new_unique();
    let mut capped = super::scope::capped(SOL);
    capped.limits[1].value = gone.to_bytes();
    capped.limits.sort_by_key(|limit| limit.input);
    let scope = changes.payer_scope(vec![rule_entry("org:solana.org"), restriction(capped)]).unwrap();
    let vault = changes.vault();
    let rule = "interface:solana.org/token.transfer@^1";

    let text = format!("limit:{rule} where amount <= 1 and mint == {gone}");
    let by_text = serde_json::json!({ "authority": vault.to_string(), "scope": scope.to_string(), "remove": [text] });
    let refused = changes.run("narrow", &by_text.to_string()).unwrap_err();
    assert!(refused.to_string().contains("TooManyRounds"), "{refused}");

    let data = changes.setup.svm.get_account(&scope).unwrap().data;
    let stored = Scope::parse(&data).unwrap().entries.iter().find(|entry| !entry.allows()).copied().unwrap();
    let hash = Address::new_from_array(solana_sha256_hasher::hash(bytemuck::bytes_of(&stored)).to_bytes());
    let by_hash = serde_json::json!({
        "authority": vault.to_string(),
        "scope": scope.to_string(),
        "remove": [format!("limit:{rule} entry {hash}")],
    });
    let text = changes.run("narrow", &by_hash.to_string()).unwrap();

    assert!(text.contains(&format!("entry {hash}")), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.org"]);
    let missing = changes.run("narrow", &by_hash.to_string()).unwrap_err();
    assert!(missing.to_string().contains("noScopeEntry"), "{missing}");
}

/// A replacement takes the place of an allow entry only, so the builder refuses a restriction text.
#[test]
fn narrow_refuses_a_restriction_as_a_replacement() {
    let mut changes = ScopeChanges::new(scope_definitions!("narrow")).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("interface:solana.org/token.transfer@^1")]).unwrap();
    let vault = changes.vault();

    for replacement in [CONTACTS_ONLY, "deny:interface:solana.org/token.transfer@^1"] {
        let inputs =
            serde_json::json!({ "authority": vault.to_string(), "scope": scope.to_string(), "replace": [replacement] });
        let refused = changes.run("narrow", &inputs.to_string()).unwrap_err();
        assert!(refused.to_string().contains("badScopeLimit"), "{replacement}: {refused}");
    }
}

/// `scope.create` takes restrictions among its first entries.
#[test]
fn create_takes_restrictions_among_its_entries() {
    let mut changes = ScopeChanges::new(scope_definitions!("create")).unwrap();
    let vault = changes.vault();
    let inputs = serde_json::json!({
        "creator": vault.to_string(),
        "index": "4",
        "entries": ["org:solana.org", CONTACTS_ONLY, SWAP_DENIED],
    });
    let text = changes.run("create", &inputs.to_string()).unwrap();

    assert!(text.contains(CONTACTS_ONLY) && text.contains(SWAP_DENIED), "{text}");
    let scope = Address::find_program_address(&[SCOPE_SEED, vault.as_ref(), &[4, 0]], &registry::ID).0;
    let data = changes.setup.svm.get_account(&scope).unwrap().data;
    let restrictions = Scope::parse(&data).unwrap().entries.iter().filter(|entry| !entry.allows()).count();
    assert_eq!(restrictions, 2);
}

/// A label book limit always names a kind, so `create_scope` refuses one whose value is zero.
#[test]
fn create_refuses_a_label_book_limit_without_a_kind() {
    let mut changes = ScopeChanges::new(scope_definitions!("create")).unwrap();
    let limited = |value: [u8; 32]| {
        let to = registry::ScopeLimitArgs {
            input: solana_sha256_hasher::hash(b"to").to_bytes(),
            value,
            operator: ScopeOp::InLabelBook.into(),
            value_type: [intents_spec::BaseType::Address.into(), 0],
        };
        super::scope::entry("interface:solana.org/token.transfer@^1", vec![to])
    };

    let refused = changes.payer_scope(vec![limited([0; 32])]).unwrap_err();
    assert!(refused.is(registry::RegistryError::InvalidScopeLimit), "{refused}");
    changes.payer_scope(vec![limited(BookLimit("wallet").value().unwrap())]).unwrap();
}

/// Fills `scope` to `count` entries with allow entries of `org:` rules, written straight into its
/// account in the order that the registry keeps.
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a fixture panics like the test that calls it"
)]
fn fill(changes: &mut ScopeChanges, scope: &Address, count: usize) {
    use intents_spec::registry::scope::{EntryEffect, ScopeEntry, SCOPE_HEADER_LEN};

    let mut account = changes.setup.svm.get_account(scope).unwrap();
    let parsed = Scope::parse(&account.data).unwrap();
    let mut entries: Vec<ScopeEntry> = parsed.entries.to_vec();
    for at in entries.len()..count {
        let rule = format!("org:fill{at}");
        let mut entry = <ScopeEntry as bytemuck::Zeroable>::zeroed();
        entry.key = solana_sha256_hasher::hash(rule.as_bytes()).to_bytes();
        entry.rule[..rule.len()].copy_from_slice(rule.as_bytes());
        entry.rule_len = u8::try_from(rule.len()).unwrap();
        entry.effect = intents_spec::wire::Checked::new(EntryEffect::Allow);
        entries.push(entry);
    }

    entries.sort_by(ScopeEntry::compare);
    let count_at = 8 + core::mem::size_of::<ScopeHeader>();
    let mut data = account.data[..SCOPE_HEADER_LEN].to_vec();
    data[count_at..count_at + 4].copy_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
    data.extend_from_slice(bytemuck::cast_slice(&entries));
    account.lamports = changes.setup.svm.minimum_balance_for_rent_exemption(data.len());
    account.data = data;
    changes.setup.svm.set_account(*scope, account).unwrap();
}

/// The cost of `scope.widen` by one entry and of `scope.narrow` by one rule, through the registry's
/// builder, by the number of entries.
#[test]
fn measure_scope_intents_by_the_number_of_entries() {
    for count in [48, 128, intents_spec::registry::scope::MAX_SCOPE_ENTRIES - 1] {
        let mut units = [0; 2];
        for (action, units) in ["widen", "narrow"].into_iter().zip(&mut units) {
            let mut changes = ScopeChanges::new(match action {
                "widen" => scope_definitions!("widen"),
                _ => scope_definitions!("narrow"),
            })
            .unwrap();
            let scope = changes.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
            fill(&mut changes, &scope, count);
            let vault = changes.vault();
            let inputs = match action {
                "widen" => format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{CAPPED}"]}}"#),
                _ => format!(r#"{{"authority":"{vault}","scope":"{scope}","remove":["org:solana.foundation"]}}"#),
            };
            let sent = changes.run(action, &inputs);
            *units = sent.map(|_| changes.last_units).unwrap_or_else(|error| panic!("{action} at {count}: {error}"));
        }

        println!(
            "MEASURE scope intents at {count} entries: widen by one {} CU, narrow by one rule {} CU",
            units[0], units[1]
        );
    }
}

/// The builder refuses a widening that one instruction cannot apply, so the owner never signs it.
#[test]
fn widen_refuses_more_entries_than_one_change_adds() {
    let mut changes = ScopeChanges::new(scope_definitions!("widen")).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
    let vault = changes.vault();
    let entries: Vec<String> = (0..20).map(|at| format!(r#""org:o{at}.org""#)).collect();
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":[{}]}}"#, entries.join(","));

    let refused = changes.run("widen", &inputs).unwrap_err();
    assert!(refused.to_string().contains("tooManyAddedScopeEntries"), "{refused}");
}
