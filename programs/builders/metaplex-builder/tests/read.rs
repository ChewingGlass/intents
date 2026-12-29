//! The reader against metaplex-builder in LiteSVM: a classic mint's Token Metadata account, a
//! collectible with a master edition, a mint without metadata, and Core accounts.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{read, svm, Documents};
use metaplex_builder::{CORE_PROGRAM, TOKEN_METADATA_PROGRAM};
use solana_account::Account;
use solana_address::Address;

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/metaplex_builder.so");
const TOKEN_INTERFACE: &str =
    include_str!("../../../../definitions/solana.org/compiled/interfaces/token/metadata.json");
const TOKEN_IMPLEMENTATION: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/metaplex/tokenMetadata/metadata.json");
const COLLECTIBLE_INTERFACE: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/interfaces/collectible/metadata.json");
const CORE_IMPLEMENTATION: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/metaplex/core/metadata.json");

const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const SOL: u64 = 1_000_000_000;
const METADATA_V1: u8 = 4;
const MASTER_EDITION_V2: u8 = 6;
const ASSET_V1: u8 = 1;
const AUTHORITY_ADDRESS: u8 = 1;

fn borsh(text: &str) -> Vec<u8> {
    let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
    [&len.to_le_bytes()[..], text.as_bytes()].concat()
}

/// Token Metadata pads each text with zero bytes to its maximum length.
fn padded(text: &str, len: usize) -> Vec<u8> {
    let padding = vec![0; len.saturating_sub(text.len())];
    [&u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes()[..], text.as_bytes(), &padding].concat()
}

fn account(owner: Address, data: Vec<u8>) -> Account {
    Account { lamports: SOL, data, owner, executable: false, rent_epoch: 0 }
}

struct Setup {
    svm: LiteSVM,
    fee_payer: Keypair,
}

fn setup() -> Result<Setup, String> {
    let mut svm = svm()?;
    svm.add_program(metaplex_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    let fee_payer = Keypair::new();
    svm.airdrop(&fee_payer.pubkey(), SOL).map_err(debug)?;

    Ok(Setup { svm, fee_payer })
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

fn token_metadata_address(mint: &Address, edition: bool) -> Address {
    let program = TOKEN_METADATA_PROGRAM.to_bytes();
    let mint = mint.to_bytes();
    let seeds: Vec<&[u8]> =
        if edition { vec![b"metadata", &program, &mint, b"edition"] } else { vec![b"metadata", &program, &mint] };

    Address::find_program_address(&seeds, &TOKEN_METADATA_PROGRAM).0
}

struct Token {
    supply: u64,
    decimals: u8,
    metadata: bool,
    master_edition: bool,
}

fn add_token(setup: &mut Setup, token: &Token) -> Result<Address, String> {
    let mint = Keypair::new().pubkey();
    let data = [&[0u8; 36][..], &token.supply.to_le_bytes(), &[token.decimals, 1], &[0; 36]].concat();
    setup.svm.set_account(mint, account(TOKEN_PROGRAM, data)).map_err(debug)?;

    if token.metadata {
        let fields = [padded("Glass", 32), padded("GLAS", 10), padded("https://example.com/glass.json", 200)].concat();
        let data = [&[METADATA_V1][..], &[7; 32], mint.as_ref(), &fields, &[0; 40]].concat();
        setup
            .svm
            .set_account(token_metadata_address(&mint, false), account(TOKEN_METADATA_PROGRAM, data))
            .map_err(debug)?;
    }

    if token.master_edition {
        let data = [&[MASTER_EDITION_V2][..], &[0; 17]].concat();
        setup
            .svm
            .set_account(token_metadata_address(&mint, true), account(TOKEN_METADATA_PROGRAM, data))
            .map_err(debug)?;
    }

    Ok(mint)
}

fn read_token(setup: &mut Setup, token: &Token) -> Result<Vec<u8>, String> {
    let mint = add_token(setup, token)?;
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/token.metadata@^1",
             "implementation": "chewing.glass/metaplex.tokenMetadata.metadata@^1", "inputs": {{ "mint": "{mint}" }} }}"#
    );
    let documents =
        Documents::compile(&[TOKEN_INTERFACE], &[TOKEN_IMPLEMENTATION], &intent, &setup.fee_payer.pubkey())?;

    Ok(read(&setup.svm, &documents)?.result.outputs)
}

fn glass(collectible: bool) -> Vec<u8> {
    [borsh("Glass"), borsh("GLAS"), borsh("https://example.com/glass.json"), vec![u8::from(collectible)]].concat()
}

#[test]
fn reads_a_token_metadata_account_without_its_padding() {
    let mut setup = setup().unwrap();
    let token = Token { supply: 1_000_000, decimals: 6, metadata: true, master_edition: false };

    assert_eq!(read_token(&mut setup, &token).unwrap(), glass(false));
}

#[test]
fn a_single_token_with_a_master_edition_is_a_collectible() {
    let mut setup = setup().unwrap();
    let token = Token { supply: 1, decimals: 0, metadata: true, master_edition: true };

    assert_eq!(read_token(&mut setup, &token).unwrap(), glass(true));
}

#[test]
fn a_mint_without_metadata_states_empty_texts() {
    let mut setup = setup().unwrap();
    let token = Token { supply: 1, decimals: 0, metadata: false, master_edition: false };

    assert_eq!(read_token(&mut setup, &token).unwrap(), [borsh(""), borsh(""), borsh(""), vec![0]].concat());
}

fn read_asset(setup: &mut Setup, data: Vec<u8>) -> Result<Vec<u8>, String> {
    let asset = Keypair::new().pubkey();
    setup.svm.set_account(asset, account(CORE_PROGRAM, data)).map_err(debug)?;

    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/collectible.metadata@^1",
             "implementation": "chewing.glass/metaplex.core.metadata@^1", "inputs": {{ "asset": "{asset}" }} }}"#
    );
    let documents =
        Documents::compile(&[COLLECTIBLE_INTERFACE], &[CORE_IMPLEMENTATION], &intent, &setup.fee_payer.pubkey())?;

    Ok(read(&setup.svm, &documents)?.result.outputs)
}

#[test]
fn reads_a_core_asset_after_its_update_authority() {
    let mut setup = setup().unwrap();
    let owner = [9u8; 32];
    let fields = [borsh("Glass One"), borsh("https://example.com/one.json"), vec![0]].concat();
    let data = [&[ASSET_V1][..], &owner, &[AUTHORITY_ADDRESS], &[5; 32], &fields].concat();

    let expected = [&owner[..], &borsh("Glass One"), &borsh("https://example.com/one.json")].concat();

    assert_eq!(read_asset(&mut setup, data).unwrap(), expected);
}

/// The implementation's `applies` hint names the asset's key byte, so the reader refuses another
/// account of Core before the builder runs.
#[test]
fn another_account_of_core_does_not_apply() {
    let mut setup = setup().unwrap();
    let data = [&[2u8][..], &[9; 32], &[0], &borsh("Glass"), &borsh("")].concat();

    let refused = read_asset(&mut setup, data).unwrap_err();

    assert!(refused.contains("applies check 0 does not hold"), "{refused}");
}
