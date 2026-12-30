//! The invariant, as a table of attack shapes: the attacker controls every instruction of the span,
//! and the only thing it cannot change is the signed intent. No signer input loses value or
//! authority beyond what the postconditions state. The payer `PAYER` is no signer input, and it
//! loses no token and no authority. Each row adds one account to an SPL Token
//! transfer of 100 tokens from `FROM`, with its state before and after the span, and states whether
//! the guards hold. The honest rows show what a normal use of the same account may still do.
//!
//! Each row also runs with the transfer as a remote recipe, which no one rebuilds. It gets the same
//! result: an account of a kind that the guards read keeps every guard, and one of an unknown kind is
//! unguarded under both recipes.

extern crate std;

use alloc::vec::Vec;
use std::string::String;

use intents_compiler::Catalog;
use intents_engine::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_engine::{associated_token_account, Payers, Recipe};
use intents_spec::Address;

use crate::guards::leaked;
use crate::kinds::{
    AccountState, LOOKUP_TABLE_PROGRAM, STAKE_PROGRAM, SYSTEM_PROGRAM, UPGRADEABLE_LOADER, VOTE_PROGRAM,
};
use crate::{Guard, GuardError, GuardedAccount};

const FROM: Address = Address([1; 32]);
const PAYER: Address = Address([2; 32]);
const MINT: Address = Address([3; 32]);
const SOURCE: Address = Address([4; 32]);
const TO: Address = Address([6; 32]);
const DESTINATION: Address = Address([8; 32]);
const THIEF: Address = Address([9; 32]);
const TARGET: Address = Address([10; 32]);
const OTHER_MINT: Address = Address([11; 32]);
const POOL_PROGRAM: Address = Address([12; 32]);
const RENT: u64 = 2_039_280;
const SOL: u64 = 1_000_000_000;

#[derive(Clone)]
struct State {
    owner: Address,
    lamports: u64,
    data: Vec<u8>,
}

fn state(owner: Address, lamports: u64, data: Vec<u8>) -> State {
    State { owner, lamports, data }
}

fn absent() -> State {
    state(SYSTEM_PROGRAM, 0, Vec::new())
}

fn token(mint: Address, owner: Address, amount: u64) -> Vec<u8> {
    [&mint.0[..], &owner.0, &amount.to_le_bytes(), &[0; 165 - 72]].concat()
}

/// A token account with `delegate` and `close` set.
fn token_with(owner: Address, delegate: Option<Address>, close: Option<Address>) -> Vec<u8> {
    let option = |key: Option<Address>| key.map_or([0u8; 36].to_vec(), |key| [&[1, 0, 0, 0][..], &key.0].concat());

    [&OTHER_MINT.0[..], &owner.0, &0u64.to_le_bytes(), &option(delegate), &[1], &[0; 12], &[0; 8], &option(close)]
        .concat()
}

/// `data` of a token account that holds 5 tokens, so it is not blank.
fn funded(mut data: Vec<u8>) -> Vec<u8> {
    data[64..72].copy_from_slice(&5u64.to_le_bytes());

    data
}

fn mint(authority: Address, supply: u64) -> Vec<u8> {
    [&[1, 0, 0, 0][..], &authority.0, &supply.to_le_bytes(), &[6, 1], &[0; 36]].concat()
}

/// A Token-2022 mint with one extension of `kind` whose value is `value`.
fn extended_mint(authority: Address, kind: u16, value: &[u8]) -> Vec<u8> {
    let len = u16::try_from(value.len()).unwrap();

    [&mint(authority, 0)[..], &[0; 165 - 82], &[1], &kind.to_le_bytes(), &len.to_le_bytes(), value].concat()
}

fn nonce(authority: Address, value: u8) -> Vec<u8> {
    [&[1, 0, 0, 0, 1, 0, 0, 0][..], &authority.0, &[value; 32], &5_000u64.to_le_bytes()].concat()
}

fn stake(withdrawer: Address) -> Vec<u8> {
    [&[2, 0, 0, 0][..], &[0; 8], &FROM.0, &withdrawer.0, &[0; 200 - 76]].concat()
}

fn lookup_table(authority: Address, extended: u8) -> Vec<u8> {
    [&[1, 0, 0, 0][..], &[0xff; 8], &[extended; 8], &[0], &[1], &authority.0, &[0; 2], &[5; 32]].concat()
}

fn vote(withdrawer: Address) -> Vec<u8> {
    [&[2, 0, 0, 0][..], &[5; 32], &withdrawer.0, &[0; 100]].concat()
}

fn buffer(authority: Address) -> Vec<u8> {
    [&[1, 0, 0, 0][..], &[1], &authority.0, &[0xaa; 16]].concat()
}

/// A Token-2022 account of `owner` with a transfer fee amount, an extension that the remote coverage
/// does not read.
fn fee_token(owner: Address) -> Vec<u8> {
    [&token_with(owner, None, None)[..], &[2], &2u16.to_le_bytes(), &8u16.to_le_bytes(), &[0; 8]].concat()
}

fn ata(owner: &Address, token_program: &Address) -> Address {
    associated_token_account(owner, &OTHER_MINT, token_program).unwrap()
}

/// The transfer as an endpoint builds it: only the postconditions and the guards bound the span.
const REMOTE_TRANSFER: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/remote.splToken.transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "solana.org/token.transfer@^1.1",
  "applies": [
    { "account": "{inputs.mint}", "owner": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA" },
    { "value": "{inputs.memo}", "present": false }
  ],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by an endpoint",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
  "postConditions": [
    { "invokesOnly": ["TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"] },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" } }
  ]
}"#;

#[derive(Clone, Copy, Debug)]
enum Build {
    Static,
    Remote,
}

/// The transfer of 100 tokens from `FROM` to `TO`, with the rent payer `PAYER`.
fn documents(build: Build) -> [Vec<u8>; 3] {
    let mut catalog = Catalog::default()
        .with_publisher("solana.org", Address([7; 32]))
        .with_publisher("chewing.glass", Address([9; 32]))
        .compile_every_read_interface(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../definitions"
        )));
    let base58 = |address: Address| bs58::encode(address.0).into_string();
    let interface = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json");
    let interface = catalog.compile_interface(interface).unwrap().bytes.clone();
    let implementation = match build {
        Build::Static => {
            include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json")
        }
        Build::Remote => REMOTE_TRANSFER,
    };
    let implementation = catalog.compile_implementation(implementation).unwrap().bytes.clone();
    let intent = include_str!("../../../../fixtures/intents/spl-token-transfer.json")
        .replace(
            "solana.org/splToken.transfer",
            match build {
                Build::Static => "solana.org/splToken.transfer",
                Build::Remote => "chewing.glass/remote.splToken.transfer",
            },
        )
        .replace("7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU", &base58(FROM))
        .replace("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", &base58(MINT))
        .replace("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM", &base58(TO));

    [interface, implementation, catalog.compile_intent(&intent).unwrap().bytes]
}

fn account(address: Address, state: &State) -> GuardedAccount<'_> {
    GuardedAccount { address: leaked(address), owner: &state.owner, lamports: state.lamports, data: &state.data }
}

/// The guards of the static transfer with one more account at `at`, from `before` to `after`.
fn holds(at: Address, before: &State, after: &State) -> Result<(), GuardError> {
    holds_built(Build::Static, at, before, after)
}

fn holds_built(build: Build, at: Address, before: &State, after: &State) -> Result<(), GuardError> {
    holds_with(build, &[Change { at, before: before.clone(), after: after.clone() }])
}

/// One more account of the span, from its state before to its state after.
struct Change {
    at: Address,
    before: State,
    after: State,
}

fn holds_with(build: Build, changes: &[Change]) -> Result<(), GuardError> {
    let [interface, implementation, intent] = documents(build);
    let payers = Payers { fee: &PAYER, rent: &PAYER };
    let recipe = Recipe::parse(&interface, &implementation, &intent, payers).unwrap();
    let signers = [PAYER, FROM];
    let (source, source_after) = (token(MINT, FROM, 300_000_000), token(MINT, FROM, 200_000_000));
    let (destination, destination_after) = (token(MINT, TO, 7), token(MINT, TO, 100_000_007));
    let held = |data: Vec<u8>| state(TOKEN_PROGRAM, RENT, data);
    let (source, source_after) = (held(source), held(source_after));
    let (destination, destination_after) = (held(destination), held(destination_after));
    let payer = state(SYSTEM_PROGRAM, 10 * SOL, Vec::new());
    let fixed_before = [account(SOURCE, &source), account(DESTINATION, &destination), account(PAYER, &payer)];
    let fixed_after =
        [account(SOURCE, &source_after), account(DESTINATION, &destination_after), account(PAYER, &payer)];
    let accounts_before: Vec<_> =
        fixed_before.into_iter().chain(changes.iter().map(|change| account(change.at, &change.before))).collect();
    let accounts_after: Vec<_> =
        fixed_after.into_iter().chain(changes.iter().map(|change| account(change.at, &change.after))).collect();
    let present: Vec<_> = recipe.present_signers().unwrap().collect::<Result<_, _>>().unwrap();
    let guard = Guard {
        recipe: &recipe,
        outputs: &[],
        accounts: &accounts_before,
        rent_cap: 0,
        signers: &signers,
        signer_inputs: &present,
    };

    guard.holds(&accounts_after)
}

struct Row {
    name: &'static str,
    at: Address,
    before: State,
    after: State,
    holds: bool,
}

fn row(name: &'static str, before: State, after: State, holds: bool) -> Row {
    Row { name, at: TARGET, before, after, holds }
}

/// A row whose account is the transfer's mint, which the inflow names.
fn mint_row(name: &'static str, before: State, after: State, holds: bool) -> Row {
    Row { name, at: MINT, before, after, holds }
}

/// A row whose account is the signing sender, which a program takes over.
fn sender_row(name: &'static str, lamports: u64, after: State) -> Row {
    Row { name, at: FROM, before: state(SYSTEM_PROGRAM, lamports, Vec::new()), after, holds: false }
}

fn rows() -> Vec<Row> {
    let system = |lamports, data| state(SYSTEM_PROGRAM, lamports, data);
    let t22 = |data: Vec<u8>| state(TOKEN_2022_PROGRAM, RENT, data);
    let token_state = |data: Vec<u8>| state(TOKEN_PROGRAM, RENT, data);

    alloc::vec![
        row("a nonce advances", system(3 * SOL, nonce(FROM, 1)), system(3 * SOL, nonce(FROM, 2)), true),
        row("a nonce withdrawal", system(3 * SOL, nonce(FROM, 1)), system(RENT, nonce(FROM, 1)), false),
        row("a nonce's authority passes", system(3 * SOL, nonce(FROM, 1)), system(3 * SOL, nonce(THIEF, 1)), false),
        row(
            "a stake withdrawal",
            state(STAKE_PROGRAM, 5 * SOL, stake(FROM)),
            state(STAKE_PROGRAM, RENT, stake(FROM)),
            false
        ),
        row(
            "a stake's withdrawer passes",
            state(STAKE_PROGRAM, SOL, stake(FROM)),
            state(STAKE_PROGRAM, SOL, stake(THIEF)),
            false
        ),
        row("an empty token account closes", token_state(token(OTHER_MINT, FROM, 0)), absent(), false),
        row(
            "an empty token account passes",
            token_state(token(OTHER_MINT, FROM, 0)),
            token_state(token(OTHER_MINT, THIEF, 0)),
            false
        ),
        mint_row("a mint grows by the inflow", token_state(mint(FROM, 5)), token_state(mint(FROM, 100_000_005)), true),
        mint_row(
            "a mint grows past the inflow",
            token_state(mint(FROM, 5)),
            token_state(mint(FROM, 100_000_006)),
            false
        ),
        mint_row("a mint's authority passes", token_state(mint(FROM, 5)), token_state(mint(THIEF, 5)), false),
        row("a new account of FROM with a delegate", absent(), token_state(token_with(FROM, Some(THIEF), None)), false),
        row(
            "a new account of FROM with a close authority",
            absent(),
            token_state(token_with(FROM, None, Some(THIEF))),
            false
        ),
        row("a new account of FROM", absent(), token_state(token_with(FROM, None, None)), true),
        row("a new account of another key", absent(), token_state(token_with(THIEF, Some(TO), None)), true),
        row("a new mint of FROM past the inflows", absent(), token_state(mint(FROM, 1)), false),
        row(
            "a funded address becomes FROM's account with a delegate",
            system(SOL, Vec::new()),
            token_state(token_with(FROM, Some(THIEF), None)),
            false
        ),
        row(
            "a permanent delegate passes",
            t22(extended_mint(FROM, 12, &FROM.0)),
            t22(extended_mint(FROM, 12, &THIEF.0)),
            false
        ),
        row(
            "a transfer hook program changes",
            t22(extended_mint(FROM, 14, &[FROM.0, [0; 32]].concat())),
            t22(extended_mint(FROM, 14, &[FROM.0, THIEF.0].concat())),
            false
        ),
        row(
            "a metadata pointer moves",
            t22(extended_mint(FROM, 18, &[FROM.0, [5; 32]].concat())),
            t22(extended_mint(FROM, 18, &[FROM.0, THIEF.0].concat())),
            false
        ),
        row("a mint closes to another key", t22(extended_mint(FROM, 3, &FROM.0)), absent(), false),
        row("a mint with another key's close authority closes", t22(extended_mint(THIEF, 3, &THIEF.0)), absent(), true),
        row(
            "a lookup table is extended",
            state(LOOKUP_TABLE_PROGRAM, SOL, lookup_table(FROM, 1)),
            state(LOOKUP_TABLE_PROGRAM, SOL, lookup_table(FROM, 2)),
            true
        ),
        row(
            "a lookup table's authority passes",
            state(LOOKUP_TABLE_PROGRAM, SOL, lookup_table(FROM, 1)),
            state(LOOKUP_TABLE_PROGRAM, SOL, lookup_table(THIEF, 1)),
            false
        ),
        row(
            "a lookup table closes to another key",
            state(LOOKUP_TABLE_PROGRAM, SOL, lookup_table(FROM, 1)),
            absent(),
            false
        ),
        row(
            "a vote account's withdrawer passes",
            state(VOTE_PROGRAM, SOL, vote(FROM)),
            state(VOTE_PROGRAM, SOL, vote(THIEF)),
            false
        ),
        row(
            "a vote account pays out",
            state(VOTE_PROGRAM, 2 * SOL, vote(FROM)),
            state(VOTE_PROGRAM, SOL, vote(FROM)),
            false
        ),
        row(
            "a buffer's authority passes",
            state(UPGRADEABLE_LOADER, SOL, buffer(FROM)),
            state(UPGRADEABLE_LOADER, SOL, buffer(THIEF)),
            false
        ),
        row("a buffer closes to another key", state(UPGRADEABLE_LOADER, SOL, buffer(FROM)), absent(), false),
        row(
            "a pool of an unknown program changes",
            state(POOL_PROGRAM, SOL, alloc::vec![1; 8]),
            state(POOL_PROGRAM, 2 * SOL, alloc::vec![2; 8]),
            true
        ),
        row(
            "a Token-2022 account of FROM with an unread extension passes",
            t22(fee_token(FROM)),
            t22(fee_token(THIEF)),
            false
        ),
        row(
            "a Token-2022 account of FROM with an unread extension stays",
            t22(fee_token(FROM)),
            t22(fee_token(FROM)),
            true
        ),
        row(
            "a payer's token account is debited",
            token_state(token(OTHER_MINT, PAYER, 5)),
            token_state(token(OTHER_MINT, PAYER, 4)),
            false
        ),
        row(
            "a payer's token account is credited",
            token_state(token(OTHER_MINT, PAYER, 5)),
            token_state(token(OTHER_MINT, PAYER, 6)),
            true
        ),
        row(
            "a payer's token account passes",
            token_state(token(OTHER_MINT, PAYER, 5)),
            token_state(token(OTHER_MINT, THIEF, 5)),
            false
        ),
        row(
            "a payer's token account gets a delegate",
            token_state(token_with(PAYER, None, None)),
            token_state(token_with(PAYER, Some(THIEF), None)),
            false
        ),
        row(
            "a payer's token account gets a close authority",
            token_state(token_with(PAYER, None, None)),
            token_state(token_with(PAYER, None, Some(THIEF))),
            false
        ),
        row(
            "a payer's token account that holds tokens gets a delegate",
            token_state(funded(token_with(PAYER, None, None))),
            token_state(funded(token_with(PAYER, Some(THIEF), None))),
            false
        ),
        row(
            "a payer's token account that holds tokens gets a close authority",
            token_state(funded(token_with(PAYER, None, None))),
            token_state(funded(token_with(PAYER, None, Some(THIEF)))),
            false
        ),
        row(
            "a sender's token account that holds tokens gets a delegate",
            token_state(funded(token_with(FROM, None, None))),
            token_state(funded(token_with(FROM, Some(THIEF), None))),
            false
        ),
        row(
            "a sender's token account that holds tokens gets a close authority",
            token_state(funded(token_with(FROM, None, None))),
            token_state(funded(token_with(FROM, None, Some(THIEF)))),
            false
        ),
        row("a payer's mint grows", token_state(mint(PAYER, 5)), token_state(mint(PAYER, 6)), false),
        row("a payer's mint authority passes", token_state(mint(PAYER, 5)), token_state(mint(THIEF, 5)), false),
        row("a payer's nonce authority passes", system(SOL, nonce(PAYER, 1)), system(SOL, nonce(THIEF, 1)), false),
        sender_row("a funded sender passes to a program", SOL, state(POOL_PROGRAM, SOL, Vec::new())),
        sender_row("an empty sender passes to a program", 0, state(POOL_PROGRAM, 0, Vec::new())),
        sender_row("an empty sender passes to a program that funds it", 0, state(POOL_PROGRAM, SOL, Vec::new())),
        sender_row(
            "an empty sender passes to a program that writes data",
            0,
            state(POOL_PROGRAM, SOL, alloc::vec![1; 16])
        ),
    ]
}

#[test]
fn no_signer_loses_value_or_authority_beyond_its_postconditions() {
    let failures: Vec<String> = [Build::Static, Build::Remote]
        .into_iter()
        .flat_map(|build| rows().into_iter().map(move |row| (build, row)))
        .filter_map(|(build, row)| {
            let result = holds_built(build, row.at, &row.before, &row.after);
            let expected = if row.holds { Ok(()) } else { Err(GuardError::Violated) };

            (result != expected).then(|| std::format!("{build:?} {}: {result:?}", row.name))
        })
        .collect();

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// An empty wrapped SOL account owned by `owner`, with `delegate` and `close` set.
fn native(owner: Address, delegate: Option<Address>, close: Option<Address>) -> State {
    let mut data = token_with(owner, delegate, close);
    data[..32].copy_from_slice(&intents_spec::chain::token::WRAPPED_SOL.0);
    data[109..121].copy_from_slice(&[&[1, 0, 0, 0][..], &RENT.to_le_bytes()].concat());

    state(TOKEN_PROGRAM, RENT, data)
}

/// Accounts whose lamports `FROM` can move, but not alone. Another key can move them too, by the
/// instruction that each name gives, so SOL that `FROM` sends there is an outflow. Each kind with
/// authorities has a row, and a new kind fails to compile until it has one.
fn shared_with_thief(kind: AccountState) -> Vec<(&'static str, State)> {
    let t22 = |data: Vec<u8>| state(TOKEN_2022_PROGRAM, RENT, data);
    let token_state = |data: Vec<u8>| state(TOKEN_PROGRAM, RENT, data);
    let mut stake_under_lockup = stake(FROM);
    stake_under_lockup[92..124].copy_from_slice(&THIEF.0);

    match kind {
        AccountState::Token { .. } => alloc::vec![
            ("THIEF's wrapped SOL that FROM closes: Transfer", native(THIEF, None, Some(FROM))),
            ("FROM's wrapped SOL with THIEF's delegate: Transfer", native(FROM, Some(THIEF), None)),
            ("FROM's wrapped SOL that THIEF closes: CloseAccount", native(FROM, None, Some(THIEF))),
            (
                "THIEF's token account that FROM closes: WithdrawExcessLamports",
                token_state(token_with(THIEF, None, Some(FROM)))
            ),
        ],
        AccountState::Mint => {
            alloc::vec![(
                "a mint that FROM closes and THIEF mints: WithdrawExcessLamports",
                t22(extended_mint(THIEF, 3, &FROM.0))
            )]
        }
        AccountState::Stake => {
            alloc::vec![("FROM's stake under THIEF's lockup: Withdraw", state(STAKE_PROGRAM, SOL, stake_under_lockup))]
        }
        AccountState::Nonce
        | AccountState::ProgramData
        | AccountState::Buffer
        | AccountState::LookupTable
        | AccountState::Vote
        | AccountState::Declared
        | AccountState::Absent
        | AccountState::Wallet
        | AccountState::Loader
        | AccountState::Unknown => Vec::new(),
    }
}

/// `FROM` sends 100 SOL into each account of `shared_with_thief`. Before, the guards summed that
/// account with `FROM`, so the SOL stayed `FROM`'s, and its owner took it after the span.
#[test]
fn sol_in_an_account_that_another_key_can_also_move_is_not_the_senders() {
    let kinds = [AccountState::Token { blank: false }, AccountState::Mint, AccountState::Stake];
    let sender = |lamports| state(SYSTEM_PROGRAM, lamports, Vec::new());
    let failures: Vec<String> = [Build::Static, Build::Remote]
        .into_iter()
        .flat_map(|build| kinds.into_iter().flat_map(shared_with_thief).map(move |row| (build, row)))
        .filter_map(|(build, (name, before))| {
            let after = State { lamports: before.lamports.checked_add(100 * SOL).unwrap(), ..before.clone() };
            let changes = [
                Change { at: FROM, before: sender(200 * SOL), after: sender(100 * SOL) },
                Change { at: TARGET, before, after },
            ];
            let result = holds_with(build, &changes);

            (result != Err(GuardError::Violated)).then(|| std::format!("{build:?} {name}: {result:?}"))
        })
        .collect();

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The sender's associated token account, created in the span, may not end with another owner. An
/// account at another address may.
#[test]
fn a_new_associated_token_account_of_a_signer_keeps_its_owner() {
    let token_state = |program: Address| state(program, RENT, token_with(THIEF, None, None));

    for program in [TOKEN_PROGRAM, TOKEN_2022_PROGRAM] {
        assert_eq!(holds(ata(&FROM, &program), &absent(), &token_state(program)), Err(GuardError::Violated));
        assert_eq!(holds(ata(&THIEF, &program), &absent(), &token_state(program)), Ok(()));
    }

    assert_eq!(holds(TARGET, &absent(), &token_state(TOKEN_PROGRAM)), Ok(()), "not an associated token account");
}
