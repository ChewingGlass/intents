use bytemuck::{bytes_of, Zeroable};
use intents_guards::{guarded_addresses, Meta};
use intents_spec::wire::{PodU32, PodU64};
use intents_spec::{AccountRole, Address as SpecAddress};
use registry::instruction as ix;
use scope_guard::state::{config_address, counter_address, ConfigV1, MintRule, TimingRule, VERSION};

use super::scope::{entry, install, Scopes};
use super::*;

mod token2022;

pub(super) fn metas([program, config, counter, wallet]: [Address; 4]) -> [AccountMeta; 4] {
    [
        AccountMeta::new_readonly(program, false),
        AccountMeta::new_readonly(config, false),
        AccountMeta::new(counter, false),
        AccountMeta::new_readonly(wallet, false),
    ]
}

pub(super) fn append_end_accounts(
    end: &mut Instruction,
    span: &[intents_planner::Instruction],
    raised: &[SpecAddress],
    guard: [Address; 4],
    scope: Address,
) -> Result<(), Failure> {
    let payer = end.accounts.first().ok_or_else(|| failure("missing payer".into()))?.pubkey;
    let [_, _, _, wallet] = guard;
    let named = span.iter().flat_map(|ix| &ix.accounts).map(|meta| {
        let role = if raised.contains(&meta.address) && meta.address != spec_address(&payer) {
            meta.role.union(AccountRole::Writable)
        } else {
            meta.role
        };

        Meta { address: meta.address, role }
    });
    let tracked = guarded_addresses(named, &spec_address(&payer))
        .into_iter()
        .filter(|address| address.0 != payer.to_bytes() && address.0 != wallet.to_bytes())
        .map(|address| AccountMeta::new_readonly(Address::new_from_array(address.0), false));

    end.accounts.extend(metas(guard).into_iter().chain([AccountMeta::new_readonly(scope, false)]).chain(tracked));

    Ok(())
}

pub(crate) struct Guarded {
    pub(crate) setup: Setup,
    pub(crate) scope: Scopes,
    config: ConfigV1,
}

/// The key of the wallet that a guarded fixture installs under its scope.
pub(crate) fn guarded_owner() -> Keypair {
    Keypair::new_from_array([0x95; 32])
}

impl Guarded {
    fn new(implementation: &'static str) -> Result<Self, Failure> {
        Self::for_definition(definitions::TOKEN_TRANSFER, implementation)
    }

    fn for_definition(interface: &'static str, implementation: &'static str) -> Result<Self, Failure> {
        Self::around(Setup::for_definition(interface, implementation)?)
    }

    /// Adds the guard program, a scope that admits `chewing.glass`, and the guarded wallet to `setup`.
    pub(crate) fn around(mut setup: Setup) -> Result<Self, Failure> {
        let binary = include_bytes!("../../../../../target/deploy/scope_guard.so");
        setup.svm.add_program(scope_guard::ID, binary).map_err(|error| failure(format!("{error:?}")))?;
        let scope = Scopes::new();
        scope.create(&mut setup, vec![entry("org:chewing.glass", vec![])], 300)?;
        install(&mut setup, guarded_owner(), scope.key)?;
        let config = ConfigV1 { version: VERSION, scope: spec_address(&scope.key), ..ConfigV1::zeroed() };

        Ok(Self { setup, scope, config })
    }

    pub(crate) fn set_rules(&mut self, rules: &[MintRule], timings: &[TimingRule]) -> Result<(), Failure> {
        self.configure(rules, timings)?;

        let config = config_address(&self.scope.key);
        let wallet = self.setup.wallet.system_address();
        let counter = counter_address(&self.scope.key, &wallet);
        let register = guard_ix(
            [
                AccountMeta::new(self.scope.admin.pubkey(), true),
                AccountMeta::new_readonly(self.scope.key, false),
                AccountMeta::new_readonly(config, false),
                AccountMeta::new_readonly(wallet, false),
                AccountMeta::new(counter, false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            scope_guard::REGISTER,
        );
        send(&mut self.setup.svm, &[register], &[&self.scope.admin])?;

        let guard = Some(registry::ScopeGuardArgs { program: scope_guard::ID, config });
        self.scope.change(&mut self.setup, ix::ScopeSetGuard { guard }, &self.scope.admin)?;
        self.setup.guard = Some([scope_guard::ID, config, counter, wallet]);

        Ok(())
    }

    /// Creates or replaces the guard's config of the scope.
    fn configure(&mut self, rules: &[MintRule], timings: &[TimingRule]) -> Result<TransactionMetadata, Failure> {
        self.config.mint_count = u8::try_from(rules.len()).map_err(|error| failure(error.to_string()))?;
        self.config.timing_count = u8::try_from(timings.len()).map_err(|error| failure(error.to_string()))?;
        self.config.mints = [MintRule::zeroed(); scope_guard::state::MAX_MINTS];
        self.config.timings = [TimingRule::zeroed(); scope_guard::state::MAX_TIMINGS];
        self.config.mints.iter_mut().zip(rules).for_each(|(at, rule)| *at = *rule);
        self.config.timings.iter_mut().zip(timings).for_each(|(at, timing)| *at = *timing);

        let configure = guard_ix(
            [
                AccountMeta::new(self.scope.admin.pubkey(), true),
                AccountMeta::new_readonly(self.scope.key, false),
                AccountMeta::new(config_address(&self.scope.key), false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            &[scope_guard::CONFIGURE.as_slice(), bytes_of(&self.config)].concat(),
        );

        send(&mut self.setup.svm, &[configure], &[&self.scope.admin])
    }
}

fn guard_ix<const N: usize>(accounts: [AccountMeta; N], data: &[u8]) -> Instruction {
    Instruction { program_id: scope_guard::ID, accounts: accounts.into(), data: data.to_vec() }
}

pub(crate) fn cap(mint: Address, amount: u64) -> MintRule {
    MintRule {
        mint: spec_address(&mint),
        window_seconds: PodU32::new(20),
        mode: MintRule::AMOUNT,
        reserved: [0; 3],
        limit: PodU64::new(amount),
    }
}

#[test]
fn a_loosening_delay_lets_the_guard_config_only_narrow() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let delay = ix::ScopeSetLoosenDelay { hours: 24 };
    guarded.scope.change(&mut guarded.setup, delay, &guarded.scope.admin).unwrap();

    let wider = guarded.configure(&[cap(Address::default(), 2 * SOL)], &[]).unwrap_err();
    assert!(wider.error.contains("Immutable"), "{wider}");
    guarded.configure(&[cap(Address::default(), 500_000_000)], &[]).unwrap();
}
