//! The definitions in `definitions`, and a catalog that compiles them.

use intents_spec::Address;

use crate::Catalog;

pub(crate) const SOLANA_ORG: Address = Address([7; 32]);
pub(crate) const CHEWING_GLASS: Address = Address([9; 32]);

pub(crate) const TOKEN_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json");
pub(crate) const SYSTEM_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json");
pub(crate) const SPL_TOKEN_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json");
pub(crate) const TOKEN_2022_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/transfer.json");

pub(crate) const INTENT_SPL_TRANSFER: &str = include_str!("../../../../fixtures/intents/spl-token-transfer.json");

/// The name of each publisher of [`publishers`], by its address.
pub(crate) fn organizations() -> crate::Organizations {
    crate::Organizations::from([(SOLANA_ORG, "solana.org".to_owned()), (CHEWING_GLASS, "chewing.glass".to_owned())])
}

pub(crate) fn publishers() -> Catalog {
    Catalog::default().with_publisher("solana.org", SOLANA_ORG).with_publisher("chewing.glass", CHEWING_GLASS)
}

/// `catalog` with every read interface of every organization, which the interfaces that state reads name.
pub(crate) fn with_reads(catalog: Catalog) -> Catalog {
    catalog.compile_every_read_interface(std::path::Path::new(DEFINITIONS))
}

pub(crate) const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions");

/// A catalog with both publishers and the `token.transfer` interface.
pub(crate) fn catalog() -> Catalog {
    let mut catalog = publishers();
    catalog.compile_interface(TOKEN_TRANSFER).unwrap();

    catalog
}

/// A catalog with the interface and every implementation.
pub(crate) fn full_catalog() -> Catalog {
    let mut catalog = catalog();
    for text in [SYSTEM_TRANSFER, SPL_TOKEN_TRANSFER, TOKEN_2022_TRANSFER] {
        catalog.compile_implementation(text).unwrap();
    }

    catalog
}

/// Replaces the one occurrence of `from` in `text`, so that a test changes exactly one thing.
pub(crate) fn edit(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "`{from}` must occur once");

    text.replace(from, to)
}

/// `text` on one line, so that an edit does not depend on how the file breaks its lines.
pub(crate) fn one_line(text: &str) -> String {
    text.lines().map(str::trim).collect::<Vec<_>>().join(" ")
}
