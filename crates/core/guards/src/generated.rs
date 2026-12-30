//! The snapshot over generated inputs. Each case holds random accounts of every kind that the guards
//! read, malformed token accounts and mints included, random postconditions over a small pool of keys
//! and mints, random payers, signers and declared kinds, and a static or a remote build. The snapshot
//! never panics. A span that changes nothing meets every guard when no postcondition asks for value
//! to arrive or to leave a closed account. A span fails that re-owns a signer's token account, debits
//! or re-owns a token account of a payer that is no signer input, assigns a signing System account, or
//! takes a lamport from a fee payer that no postcondition lets spend.

extern crate std;

use alloc::format;
use alloc::vec::Vec;
use std::sync::OnceLock;

use intents_compiler::Catalog;
use intents_engine::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_engine::{associated_token_account, Condition, DeclaredKind, Payers, Recipe};
use intents_spec::{Address, Check, RecipeKind};
use proptest::prelude::*;

use crate::coverage::RemoteBuild;
use crate::guards::{GuardInputs, GuardedAccount, Scope};
use crate::kinds::{LOOKUP_TABLE_PROGRAM, STAKE_PROGRAM, SYSTEM_PROGRAM, UPGRADEABLE_LOADER, VOTE_PROGRAM};
use crate::snapshot::Snapshot;
use crate::GuardError;

const KEYS: [Address; 4] = [Address([1; 32]), Address([2; 32]), Address([3; 32]), Address([4; 32])];
const FEE_PAYER: Address = Address([7; 32]);
const RENT_PAYER: Address = Address([8; 32]);
const SOL: Address = Address([0; 32]);
const MINTS: [Address; 2] = [Address([21; 32]), Address([22; 32])];
const OTHERS: [Address; 3] = [Address([30; 32]), Address([31; 32]), Address([32; 32])];
pub(crate) const KIND_OWNER: Address = Address([40; 32]);
const POOL_PROGRAM: Address = Address([41; 32]);

/// One generated account before the span.
#[derive(Clone, Debug)]
struct State {
    address: Address,
    owner: Address,
    lamports: u64,
    data: Vec<u8>,
}

#[derive(Clone, Debug)]
struct Case {
    states: Vec<State>,
    conditions: Vec<OwnedCondition>,
    owners: Vec<Address>,
    framed: Vec<Address>,
    fee: Address,
    rent: Address,
    rent_cap: u64,
    remote: bool,
    declared: bool,
}

fn people() -> Vec<Address> {
    KEYS.into_iter().chain([FEE_PAYER, RENT_PAYER]).collect()
}

fn key() -> impl Strategy<Value = Address> {
    prop::sample::select(people())
}

fn mint() -> impl Strategy<Value = Address> {
    prop::sample::select(MINTS.to_vec())
}

fn any_mint() -> impl Strategy<Value = Address> {
    prop::sample::select([SOL, MINTS[0], MINTS[1]].to_vec())
}

fn address() -> impl Strategy<Value = Address> {
    prop::sample::select(people().into_iter().chain(OTHERS).chain(MINTS).collect::<Vec<_>>())
}

fn amount() -> impl Strategy<Value = u128> {
    prop_oneof![Just(0u128), 1u128..1_000, 1_000_000u128..3_000_000, Just(u128::from(u64::MAX)), Just(u128::MAX),]
}

fn lamports() -> impl Strategy<Value = u64> {
    prop_oneof![Just(0u64), 1u64..5_000_000, Just(2_039_280u64), Just(u64::MAX)]
}

fn option_key(key: Option<Address>) -> Vec<u8> {
    key.map_or([0u8; 36].to_vec(), |key| [&[1, 0, 0, 0][..], &key.0].concat())
}

fn tlv(kind: u16, value: &[u8]) -> Vec<u8> {
    [&kind.to_le_bytes()[..], &u16::try_from(value.len()).unwrap().to_le_bytes(), value].concat()
}

/// A token account: mint, owner, amount, delegate, state, native amount, delegated amount, close
/// authority, then Token-2022's account type and extensions.
#[allow(clippy::too_many_arguments, reason = "a test layout of every field of a token account")]
fn token_data(
    mint: Address,
    owner: Address,
    amount: u64,
    delegate: Option<(Address, u64)>,
    native: Option<u64>,
    close: Option<Address>,
    extensions: Option<Vec<u8>>,
) -> Vec<u8> {
    let native = native.map_or([0u8; 12].to_vec(), |reserve| [&[1, 0, 0, 0][..], &reserve.to_le_bytes()].concat());
    let delegated = delegate.map_or(0, |(_, allowance)| allowance).to_le_bytes();
    let base = [
        &mint.0[..],
        &owner.0,
        &amount.to_le_bytes(),
        &option_key(delegate.map(|(key, _)| key)),
        &[1],
        &native,
        &delegated,
        &option_key(close),
    ]
    .concat();

    match extensions {
        Some(extensions) => [&base[..], &[2], &extensions].concat(),
        None => base,
    }
}

fn mint_data(authority: Option<Address>, supply: u64, extensions: Option<Vec<u8>>) -> Vec<u8> {
    let base = [&option_key(authority)[..], &supply.to_le_bytes(), &[6, 1], &option_key(None)].concat();

    match extensions {
        Some(extensions) => [&base[..], &[0; 165 - 82], &[1], &extensions].concat(),
        None => base,
    }
}

fn token_extensions() -> impl Strategy<Value = Option<Vec<u8>>> {
    prop_oneof![
        Just(None),
        Just(Some(tlv(7, &[]))),
        Just(Some(tlv(2, &[0; 8]))),
        Just(Some([tlv(7, &[]), tlv(13, &[])].concat())),
    ]
}

fn mint_extensions() -> impl Strategy<Value = Option<Vec<u8>>> {
    (key(), any::<u8>()).prop_map(|(key, pick)| match pick % 5 {
        0 => None,
        1 => Some(tlv(3, &key.0)),
        2 => Some([tlv(3, &key.0), tlv(12, &key.0)].concat()),
        3 => Some(tlv(9, &[])),
        _ => Some(tlv(29, &key.0)),
    })
}

fn token_state() -> impl Strategy<Value = State> {
    let delegate = prop::option::of((key(), 0u64..2_000));
    let native = prop::option::of(Just(2_039_280u64));
    let close = prop::option::of(key());

    (address(), mint(), key(), 0u64..3_000_000, delegate, native, close, token_extensions(), lamports(), any::<bool>())
        .prop_map(|(address, mint, owner, amount, delegate, native, close, extensions, lamports, spl)| {
            let program = if spl || extensions.is_none() { TOKEN_PROGRAM } else { TOKEN_2022_PROGRAM };
            let extensions = extensions.filter(|_| program == TOKEN_2022_PROGRAM);

            State {
                address,
                owner: program,
                lamports,
                data: token_data(mint, owner, amount, delegate, native, close, extensions),
            }
        })
}

/// An account at an associated token account's address: absent, blank, or holding an amount, with
/// the owner and the mint of the derivation.
fn associated_state() -> impl Strategy<Value = State> {
    (key(), mint(), any::<bool>(), 0u8..3, 1u64..3_000_000).prop_map(|(owner, mint, spl, shape, amount)| {
        let program = if spl { TOKEN_PROGRAM } else { TOKEN_2022_PROGRAM };
        let address = associated_token_account(&owner, &mint, &program).unwrap();
        let data = |amount| token_data(mint, owner, amount, None, None, None, None);

        match shape {
            0 => State { address, owner: SYSTEM_PROGRAM, lamports: 0, data: Vec::new() },
            1 => State { address, owner: program, lamports: 2_039_280, data: data(0) },
            _ => State { address, owner: program, lamports: 2_039_280, data: data(amount) },
        }
    })
}

fn native_kind_state() -> impl Strategy<Value = State> {
    (address(), key(), key(), any::<u8>(), lamports()).prop_map(|(address, first, second, pick, lamports)| {
        let (owner, data) = match pick % 9 {
            0 => (SYSTEM_PROGRAM, [&[1, 0, 0, 0, 1, 0, 0, 0][..], &first.0, &[9; 32], &[0; 8]].concat()),
            1 => (
                STAKE_PROGRAM,
                [&[2, 0, 0, 0][..], &[0; 8], &first.0, &second.0, &[0; 16], &first.0, &[0; 76]].concat(),
            ),
            2 => (UPGRADEABLE_LOADER, [&[3, 0, 0, 0][..], &[0; 8], &[1], &first.0, &[0xaa; 8]].concat()),
            3 => (UPGRADEABLE_LOADER, [&[1, 0, 0, 0][..], &[1], &first.0, &[0xbb; 8]].concat()),
            4 => (UPGRADEABLE_LOADER, [&[2, 0, 0, 0][..], &[5; 32]].concat()),
            5 => (
                LOOKUP_TABLE_PROGRAM,
                [&[1, 0, 0, 0][..], &[0xff; 8], &[0; 8], &[0], &[1], &first.0, &[0; 2], &[5; 32]].concat(),
            ),
            6 => (VOTE_PROGRAM, [&[2, 0, 0, 0][..], &first.0, &second.0, &[0; 64]].concat()),
            7 => (SYSTEM_PROGRAM, [7u8; 10].to_vec()),
            _ => (POOL_PROGRAM, [first.0[0], 5, 6].to_vec()),
        };

        State { address, owner, lamports, data }
    })
}

fn mint_state() -> impl Strategy<Value = State> {
    (mint(), prop::option::of(key()), 0u64..5_000_000, mint_extensions(), lamports()).prop_map(
        |(address, authority, supply, extensions, lamports)| {
            let owner = if extensions.is_some() { TOKEN_2022_PROGRAM } else { TOKEN_PROGRAM };

            State { address, owner, lamports, data: mint_data(authority, supply, extensions) }
        },
    )
}

/// An account of the kind that `kinds` declares: a key at byte 1, and a key at byte 37 that the tag
/// at byte 36 sets.
fn declared_state() -> impl Strategy<Value = State> {
    (address(), key(), key(), any::<bool>(), lamports()).prop_map(|(address, first, second, set, lamports)| {
        let data = [&[0xaa][..], &first.0, &[0; 3], &[u8::from(set)], &second.0].concat();

        State { address, owner: KIND_OWNER, lamports, data }
    })
}

/// A token account or a mint whose fields do not parse: a delegate or an authority tag of 2, or a
/// Token-2022 extension that runs past the data.
fn malformed_state() -> impl Strategy<Value = State> {
    (address(), mint(), key(), any::<u8>(), lamports()).prop_map(|(address, mint, owner, pick, lamports)| {
        let mut token = token_data(mint, owner, 5, None, None, None, None);
        let mut minted = mint_data(Some(owner), 5, None);
        let (program, data) = match pick % 3 {
            0 => {
                token[72] = 2;
                (TOKEN_PROGRAM, token)
            }
            1 => {
                minted[0] = 2;
                (TOKEN_PROGRAM, minted)
            }
            _ => (TOKEN_2022_PROGRAM, mint_data(Some(owner), 5, Some([3, 0, 40, 0, 1].to_vec()))),
        };

        State { address, owner: program, lamports, data }
    })
}

fn state() -> impl Strategy<Value = State> {
    prop_oneof![
        2 => (address(), lamports()).prop_map(|(address, lamports)| State {
            address,
            owner: SYSTEM_PROGRAM,
            lamports,
            data: Vec::new()
        }),
        3 => token_state(),
        4 => associated_state(),
        2 => native_kind_state(),
        2 => mint_state(),
        1 => declared_state(),
        1 => malformed_state(),
    ]
}

fn condition() -> impl Strategy<Value = OwnedCondition> {
    prop_oneof![
        2 => (key(), any_mint(), amount()).prop_map(|(from, mint, max)| Check::Outflow { from, mint, max }),
        3 => (key(), any_mint(), amount()).prop_map(|(to, mint, min)| Check::Inflow { to, mint, min }),
        2 => key().prop_map(|from| Check::NoOtherOutflows { from }),
        1 => (key(), mint(), key(), amount()).prop_map(|(from, mint, to, max)| Check::Delegates { from, mint, to, max }),
        1 => (key(), mint()).prop_map(|(from, mint)| Check::NoDelegate { from, mint }),
        1 => (key(), mint()).prop_map(|(from, mint)| Check::Closes { from, mint }),
    ]
}

/// A generated condition owns its addresses, because a case outlives each snapshot of it.
type OwnedCondition = Check<Address, u128>;

fn borrowed(condition: &OwnedCondition) -> Condition<'_> {
    match condition {
        Check::Outflow { from, mint, max } => Check::Outflow { from, mint, max: *max },
        Check::Inflow { to, mint, min } => Check::Inflow { to, mint, min: *min },
        Check::NoOtherOutflows { from } => Check::NoOtherOutflows { from },
        Check::InvokesOnly { programs } => Check::InvokesOnly { programs: *programs },
        Check::Delegates { from, mint, to, max } => Check::Delegates { from, mint, to, max: *max },
        Check::NoDelegate { from, mint } => Check::NoDelegate { from, mint },
        Check::Closes { from, mint } => Check::Closes { from, mint },
    }
}

/// A case. The payers are usually the two payer keys, and the fee payer often holds a funded wallet
/// that the span writes, so the payer rules have a guarded account to bound.
fn case() -> impl Strategy<Value = Case> {
    let fee_wallet = prop::option::of((1u64..5_000_000).prop_map(|lamports| State {
        address: FEE_PAYER,
        owner: SYSTEM_PROGRAM,
        lamports,
        data: Vec::new(),
    }));

    (
        (fee_wallet, prop::collection::vec(state(), 1..6)),
        prop::collection::vec(condition(), 0..5),
        prop::sample::subsequence(KEYS.to_vec(), 0..=3),
        prop::sample::subsequence(people(), 0..=4),
        prop_oneof![2 => Just(FEE_PAYER), 1 => key()],
        prop_oneof![2 => Just(RENT_PAYER), 1 => key()],
        prop::sample::select([0u64, 2_039_280, u64::MAX].to_vec()),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|((fee_wallet, states), conditions, owners, framed, fee, rent, rent_cap, remote, declared)| {
            let states = fee_wallet.into_iter().chain(states).fold(Vec::new(), |mut unique: Vec<State>, state| {
                if !unique.iter().any(|known| known.address == state.address) {
                    unique.push(state);
                }

                unique
            });

            Case { states, conditions, owners, framed, fee, rent, rent_cap, remote, declared }
        })
}

/// The kinds of an implementation that declares one kind of `KIND_OWNER`, compiled once.
pub(crate) fn kinds() -> &'static [DeclaredKind<'static>] {
    static KINDS: OnceLock<Vec<DeclaredKind<'static>>> = OnceLock::new();

    KINDS.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions");
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", Address([7; 32])).with_publisher("chewing.glass", Address([9; 32]))
            .compile_every_read_interface(std::path::Path::new(root));
        let interface = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json");
        let interface = catalog.compile_interface(interface).unwrap().bytes.clone();
        let kinds = std::format!(
            r#"  "accountKinds": [{{ "name": "test vault", "owner": "{}", "discriminator": "aa", "authorities": [{{ "offset": "1" }}, {{ "offset": "37", "tag": "01" }}] }}]"#,
            bs58::encode(KIND_OWNER.0).into_string()
        );
        let source = include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json")
            .replace("\n  \"postConditions\": [", &std::format!("\n{kinds},\n  \"postConditions\": ["));
        let implementation = catalog.compile_implementation(&source).unwrap().bytes.clone();
        let intent = include_str!("../../../../fixtures/intents/spl-token-transfer.json");
        let intent = catalog.compile_intent(intent).unwrap().bytes;
        let [interface, implementation, intent] =
            [interface, implementation, intent].map(|bytes| &*std::boxed::Box::leak(bytes.into_boxed_slice()));
        let payers = Payers { fee: &FEE_PAYER, rent: &FEE_PAYER };
        let recipe = std::boxed::Box::leak(std::boxed::Box::new(Recipe::parse(interface, implementation, intent, payers).unwrap()));

        recipe.account_kinds().unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    })
}

fn guarded(states: &[State]) -> Vec<GuardedAccount<'_>> {
    states
        .iter()
        .map(|state| GuardedAccount {
            address: &state.address,
            owner: &state.owner,
            lamports: state.lamports,
            data: &state.data,
        })
        .collect()
}

fn snapshot(case: &Case, scope: Scope) -> Result<Snapshot, GuardError> {
    let accounts = guarded(&case.states);
    let inputs = GuardInputs {
        conditions: case.conditions.iter().map(borrowed).collect(),
        owners: case.owners.clone(),
        remote: RemoteBuild::of(if case.remote { RecipeKind::Remote } else { RecipeKind::Static }),
        accounts: &accounts,
        recipe: None,
        payers: Payers { fee: &case.fee, rent: &case.rent },
        rent_cap: case.rent_cap,
        signers: &case.framed,
        created: Vec::new(),
        kinds: if case.declared { kinds().to_vec() } else { Vec::new() },
    };

    inputs.measure_payers().snapshot(scope)
}

/// Whether the guards of `case` in `scope` refuse the accounts that `change` makes of its states. A
/// case whose snapshot fails refuses every span.
fn refuses(case: &Case, scope: Scope, change: impl Fn(&mut State)) -> bool {
    let mut after = case.states.clone();
    after.iter_mut().for_each(change);

    snapshot(case, scope).and_then(|snapshot| snapshot.holds(&guarded(&after))).is_err()
}

fn scopes() -> [Scope; 2] {
    [Scope::Every, Scope::Authorities]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

    #[test]
    fn a_span_that_changes_nothing_meets_its_guards(case in case()) {
        let quiet = case.conditions.iter().all(|condition| match condition {
            Check::Inflow { min, .. } => *min == 0,
            Check::Outflow { .. } | Check::NoOtherOutflows { .. } | Check::InvokesOnly { .. } => true,
            Check::Delegates { .. } | Check::NoDelegate { .. } | Check::Closes { .. } => false,
        });

        for scope in scopes() {
            let built = snapshot(&case, scope);

            if let (true, Ok(snapshot)) = (quiet, built) {
                prop_assert_eq!(snapshot.holds(&guarded(&case.states)), Ok(()));
            }
        }
    }

    #[test]
    fn a_signers_token_account_keeps_its_owner(case in case()) {
        let closed = |owner: &[u8], mint: &[u8]| case.conditions.iter().any(|condition| {
            matches!(condition, Check::Closes { from, mint: of } if from.0 == owner && of.0 == mint)
        });
        let kept = |state: &State| {
            let account = GuardedAccount { address: &state.address, owner: &state.owner, lamports: state.lamports, data: &state.data };
            crate::guards::holding(&account)
                .is_some_and(|held| case.owners.contains(&held.authority) && !closed(&held.authority.0, &held.mint.0))
        };

        for target in case.states.iter().filter(|state| kept(state)) {
            for scope in scopes() {
                let reowned = refuses(&case, scope, |state| {
                    if state.address == target.address {
                        state.data[32..64].copy_from_slice(&[99; 32]);
                    }
                });

                prop_assert!(reowned);
            }
        }
    }

    /// A payer that is no signer input loses no token and keeps each token account's owner, unless
    /// a postcondition lets that payer send or close the mint.
    #[test]
    fn a_payer_that_is_no_signer_input_keeps_its_token_accounts(case in case()) {
        let measured: Vec<Address> = Payers { fee: &case.fee, rent: &case.rent }.measured(&case.owners).copied().collect();
        let released = |owner: &Address, mint: &Address| case.conditions.iter().any(|condition| matches!(
            condition,
            Check::Outflow { from, mint: of, .. } | Check::Closes { from, mint: of } if from == owner && of == mint
        ));
        let measured_holding = |state: &State| {
            let account = GuardedAccount { address: &state.address, owner: &state.owner, lamports: state.lamports, data: &state.data };
            crate::guards::holding(&account)
                .is_some_and(|held| measured.contains(&held.authority) && !released(&held.authority, &held.mint))
        };

        for target in case.states.iter().filter(|state| measured_holding(state)) {
            let at_target = |change: fn(&mut State)| move |state: &mut State| {
                if state.address == target.address {
                    change(state);
                }
            };
            let debit = |state: &mut State| {
                let amount = u64::from_le_bytes(state.data[64..72].try_into().unwrap());
                state.data[64..72].copy_from_slice(&amount.wrapping_sub(1).to_le_bytes());
            };
            let reown = |state: &mut State| state.data[32..64].copy_from_slice(&[99; 32]);

            prop_assert!(refuses(&case, Scope::Every, at_target(debit)));

            for scope in scopes() {
                prop_assert!(refuses(&case, scope, at_target(reown)));
            }
        }
    }

    #[test]
    fn a_signing_system_account_keeps_its_owner(case in case()) {
        let framed = |state: &&State| state.owner == SYSTEM_PROGRAM && case.framed.contains(&state.address);

        for target in case.states.iter().filter(framed) {
            let assigned = refuses(&case, Scope::Every, |state| {
                if state.address == target.address {
                    state.owner = POOL_PROGRAM;
                }
            });

            prop_assert!(assigned);
        }
    }

    #[test]
    fn a_fee_payer_that_no_postcondition_lets_spend_loses_nothing(case in case()) {
        let spends = case.conditions.iter().any(|condition| match condition {
            Check::Outflow { from, mint, .. } => *from == case.fee && *mint == SOL,
            Check::Closes { .. } => true,
            Check::Inflow { .. }
            | Check::NoOtherOutflows { .. }
            | Check::InvokesOnly { .. }
            | Check::Delegates { .. }
            | Check::NoDelegate { .. } => false,
        });
        let wallet = |state: &&State| {
            state.address == case.fee && state.owner == SYSTEM_PROGRAM && state.data.is_empty() && state.lamports > 0
        };

        if case.fee != case.rent && !spends && case.states.iter().any(|state| wallet(&state)) {
            let debited = refuses(&case, Scope::Every, |state| {
                if state.address == case.fee {
                    state.lamports = state.lamports.saturating_sub(1);
                }
            });

            prop_assert!(debited);
        }
    }
}
