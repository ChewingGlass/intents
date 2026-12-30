//! The reader against `read_metadata_v1` in LiteSVM: a mint with a token metadata extension, a mint
//! without one, and a mint of one token with no decimals, which is a collectible.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{read, svm, Documents};
use solana_account::Account;
use solana_address::Address;
use spl_token_2022_interface::ID as TOKEN_2022;

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/token_2022_builder.so");
const INTERFACE: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/metadata.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/metadata.json");

const SOL: u64 = 1_000_000_000;
/// The base mint is 82 bytes. Token-2022 pads it to the 165 bytes of a token account.
const PADDING: [u8; 83] = [0; 83];
const ACCOUNT_TYPE_MINT: u8 = 1;
const TOKEN_METADATA_EXTENSION: u16 = 19;

struct Metadata {
    name: &'static str,
    symbol: &'static str,
    uri: &'static str,
}

const GLASS: Metadata = Metadata { name: "Glass", symbol: "GLAS", uri: "https://example.com/glass.json" };

fn borsh(text: &str) -> Vec<u8> {
    let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
    [&len.to_le_bytes()[..], text.as_bytes()].concat()
}

/// An initialized Token-2022 mint, with the token metadata extension when `metadata` names one, and
/// `pairs` as its additional metadata after the URI.
fn mint_data(mint: &Address, supply: u64, decimals: u8, metadata: Option<&Metadata>, pairs: &[u8]) -> Vec<u8> {
    let base = [&[0u8; 36][..], &supply.to_le_bytes(), &[decimals, 1], &[0; 36]].concat();

    let Some(metadata) = metadata else { return base };

    let value =
        [&[7u8; 32][..], mint.as_ref(), &borsh(metadata.name), &borsh(metadata.symbol), &borsh(metadata.uri), pairs]
            .concat();
    let len = u16::try_from(value.len()).unwrap_or(u16::MAX);
    let extension = [&TOKEN_METADATA_EXTENSION.to_le_bytes()[..], &len.to_le_bytes(), &value].concat();

    [&base[..], &PADDING, &[ACCOUNT_TYPE_MINT], &extension].concat()
}

struct Setup {
    svm: LiteSVM,
    fee_payer: Keypair,
}

fn setup() -> Result<Setup, String> {
    let mut svm = svm()?;
    svm.add_program(token_2022_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    let fee_payer = Keypair::new();
    svm.airdrop(&fee_payer.pubkey(), SOL).map_err(debug)?;

    Ok(Setup { svm, fee_payer })
}

fn read_metadata(setup: &mut Setup, supply: u64, decimals: u8, metadata: Option<&Metadata>) -> Result<Vec<u8>, String> {
    read_with_pairs(setup, supply, decimals, metadata, &[0; 4])
}

fn read_with_pairs(
    setup: &mut Setup,
    supply: u64,
    decimals: u8,
    metadata: Option<&Metadata>,
    pairs: &[u8],
) -> Result<Vec<u8>, String> {
    let mint = Keypair::new().pubkey();
    let data = mint_data(&mint, supply, decimals, metadata, pairs);
    let account = Account { lamports: SOL, data, owner: TOKEN_2022, executable: false, rent_epoch: 0 };
    setup.svm.set_account(mint, account).map_err(debug)?;

    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/token.metadata@^1",
             "implementation": "solana.org/token2022.metadata@^1", "inputs": {{ "mint": "{mint}" }} }}"#
    );
    let documents = Documents::compile(&[INTERFACE], &[IMPLEMENTATION], &intent, &setup.fee_payer.pubkey())?;

    Ok(read(&setup.svm, &documents)?.result.outputs)
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

fn outputs(metadata: &Metadata, collectible: bool) -> Vec<u8> {
    [borsh(metadata.name), borsh(metadata.symbol), borsh(metadata.uri), vec![u8::from(collectible)]].concat()
}

#[test]
fn reads_the_token_metadata_extension() {
    let mut setup = setup().unwrap();

    assert_eq!(read_metadata(&mut setup, 1_000_000, 6, Some(&GLASS)).unwrap(), outputs(&GLASS, false));
}

#[test]
fn a_mint_without_the_extension_states_empty_texts() {
    let mut setup = setup().unwrap();
    let empty = Metadata { name: "", symbol: "", uri: "" };

    assert_eq!(read_metadata(&mut setup, 1_000_000, 6, None).unwrap(), outputs(&empty, false));
}

#[test]
fn one_token_with_no_decimals_is_a_collectible() {
    let mut setup = setup().unwrap();

    assert_eq!(read_metadata(&mut setup, 1, 0, Some(&GLASS)).unwrap(), outputs(&GLASS, true));
}

/// The reader stops after the URI, so the additional pairs that the mint authority writes cost it
/// nothing, however many they are.
#[test]
fn reads_the_texts_whatever_pairs_follow() {
    let mut setup = setup().unwrap();
    let pair = [borsh("key"), borsh("value")].concat();
    let many = [&2_000u32.to_le_bytes()[..], &pair.repeat(200)].concat();

    assert_eq!(read_with_pairs(&mut setup, 1_000_000, 6, Some(&GLASS), &many).unwrap(), outputs(&GLASS, false));
}
