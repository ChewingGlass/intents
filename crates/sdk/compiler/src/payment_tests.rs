use intents_spec::Check;
use intents_spec::{
    AddressSource, CheckKind, Encoding, Implementation, Index, Interface, Segment, ShieldedEntry, ValueRef,
};

use crate::test_support::full_catalog;
use crate::Catalog;

const EXACT: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/payment.json");
const NET: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/netPayment.json");
const ALL: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/paymentAll.json");
const PRIVATE: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/interfaces/token/privatePayment.json");
const SOL: &str = include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/payment.json");
const SPL: &str = include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/payment.json");
const TOKEN_2022: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/netPayment.json");
const SPL_ALL: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/paymentAll.json");
const TOKEN_2022_ALL: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/paymentAll.json");
const PRIVACY_RINGS: &str = include_str!(
    "../../../../definitions/chewing.glass/compiled/implementations/privacyRings/token/privatePayment.json"
);
const CIRCUIT: &str = include_str!("../../../../definitions/chewing.glass/circuits/privacyRings/confidential.json");

const FROM: ValueRef = input(0);
const TO: ValueRef = input(1);
const MINT: ValueRef = input(2);
const AMOUNT: ValueRef = input(3);
const MIN_RECEIVED: ValueRef = input(4);
const FULL_BALANCE_MINIMUM: ValueRef = input(3);

const fn input(index: u8) -> ValueRef {
    ValueRef::Input(Index::new(index))
}

fn payment_catalog() -> Catalog {
    let mut catalog = full_catalog();
    catalog.compile_circuit(CIRCUIT).unwrap();

    for interface in [EXACT, NET, ALL, PRIVATE] {
        catalog
            .compile_interface(interface)
            .unwrap_or_else(|report| panic!("{}", report.render("interface", interface)));
    }

    for implementation in [SOL, SPL, TOKEN_2022, SPL_ALL, TOKEN_2022_ALL, PRIVACY_RINGS] {
        catalog
            .compile_implementation(implementation)
            .unwrap_or_else(|report| panic!("{}", report.render("implementation", implementation)));
    }

    catalog
}

#[test]
fn public_payments_bind_the_same_asset_to_debit_and_receipt() {
    let mut catalog = payment_catalog();

    for (definition, minimum) in [(EXACT, AMOUNT), (NET, MIN_RECEIVED)] {
        let compiled = catalog.compile_interface(definition).unwrap();
        let interface = Interface::parse(&compiled.bytes).unwrap();
        let conditions = interface.post_conditions().unwrap();
        let [debit, other_outflows, credit] = conditions else { panic!("three payment conditions") };

        assert_eq!(debit.decode(), Ok(Check::Outflow { from: FROM, mint: MINT, max: AMOUNT }));
        assert_eq!(other_outflows.decode().map(|check| check.kind()), Ok(CheckKind::NoOtherOutflows));
        assert_eq!(credit.decode(), Ok(Check::Inflow { to: TO, mint: MINT, min: minimum }));
    }
}

#[test]
fn the_full_balance_payment_requires_closure_and_recipient_credit() {
    let mut catalog = payment_catalog();
    let compiled = catalog.compile_interface(ALL).unwrap();
    let interface = Interface::parse(&compiled.bytes).unwrap();
    let [close, _, receipt] = interface.post_conditions().unwrap() else { panic!("three payment conditions") };
    assert_eq!(close.decode(), Ok(Check::Closes { from: FROM, mint: MINT }));
    assert_eq!(receipt.decode(), Ok(Check::Inflow { to: TO, mint: MINT, min: FULL_BALANCE_MINIMUM }));
}

#[test]
fn the_private_payment_note_uses_the_recipient_mint_and_amount_inputs() {
    let mut catalog = payment_catalog();
    let compiled = catalog.compile_implementation(PRIVACY_RINGS).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [note] = implementation.instructions().unwrap() else { panic!("one note") };
    let [holder] = implementation.instruction_accounts(note).unwrap() else { panic!("one note owner") };
    let [mint, amount] = implementation.instruction_segments(note).unwrap() else { panic!("mint and amount") };

    let owner = implementation.accounts().unwrap().get(usize::from(*holder)).unwrap();
    assert_eq!(implementation.shielded_entry(0), Ok(Some(ShieldedEntry::Note)));
    assert_eq!(owner.address(), Ok(AddressSource::value(TO)));
    assert_eq!(mint.decode(), Ok(Segment::reference(MINT, Encoding::Address)));
    assert_eq!(amount.decode(), Ok(Segment::reference(AMOUNT, Encoding::U64Le)));
}
