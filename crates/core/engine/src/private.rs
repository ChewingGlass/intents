//! The private inputs of a shielded intent (`DESIGN.md`, 4.17): the values that only its notes read,
//! such as a private transfer's asset and amount. The pool hides them, so they never go onchain.
//! `begin_intent` gets the intent with each one blanked, and every check onchain skips a
//! guarantee or a hint that reads one. The spender's wallet checks them against the spend it
//! builds.

use intents_spec::ValueRef;
#[cfg(not(target_os = "solana"))]
use intents_spec::{wire::Inputs, BaseType, Implementation, Index, Intent, Interface};

use crate::{EngineError, Recipe};

pub(crate) fn is_private(value: ValueRef, private: u64) -> bool {
    value.input().is_some_and(|input| private.checked_shr(u32::from(u8::from(input))).is_some_and(|bits| bits & 1 == 1))
}

impl Recipe<'_> {
    /// One bit for each input that only the notes read.
    pub fn private_inputs(&self) -> Result<u64, EngineError> {
        Ok(self.implementation().private_inputs()?)
    }
}

/// Blanks each private input of `intent` in place.
#[cfg(not(target_os = "solana"))]
pub fn blank_private_inputs(
    intent: &mut [u8],
    interface: &Interface<'_>,
    implementation: &Implementation<'_>,
) -> Result<(), EngineError> {
    blank_inputs(intent, interface, implementation.private_inputs()?)
}

/// Blanks each input of a flow's intent that the step at `position` does not show
/// ([`Implementation::shown_flow_inputs`]). `step_private` holds the step's own private inputs.
#[cfg(not(target_os = "solana"))]
pub fn blank_flow_intent(
    flow_intent: &mut [u8],
    flow_interface: &Interface<'_>,
    flow: &Implementation<'_>,
    position: u8,
    recovery: bool,
    step_private: u64,
) -> Result<(), EngineError> {
    blank_inputs(
        flow_intent,
        flow_interface,
        !flow.shown_flow_inputs(intents_spec::Index::new(position), recovery, step_private)?,
    )
}

/// Blanks each input in `hidden` in place: every byte becomes 0, except the tag of an optional
/// input, so the document keeps its layout and still binds. A hidden input must be a fixed-size
/// value or absent, because a length would stay onchain.
#[cfg(not(target_os = "solana"))]
fn blank_inputs(intent: &mut [u8], interface: &Interface<'_>, hidden: u64) -> Result<(), EngineError> {
    let inputs = interface.inputs()?;
    let hidden_input = |index: Index<Inputs>| is_private(ValueRef::Input(index), hidden);

    for (input, index) in inputs.iter().zip((0u8..).map(Index::new)).filter(|(_, index)| hidden_input(*index)) {
        let range = Intent::parse(intent)?.input_range(index.into())?;
        let value = intent.get_mut(range).ok_or(EngineError::BadInput { input: index.into() })?;
        let absent = input.optional() && *value == [0];

        let value_type = input.value_type()?;
        let variable =
            value_type.array || matches!(value_type.base, BaseType::String | BaseType::Bytes | BaseType::StatedIntent);

        if variable && !absent {
            return Err(EngineError::PrivateInput { input: index });
        }

        let skip = usize::from(input.optional());
        value.iter_mut().skip(skip).for_each(|byte| *byte = 0);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use intents_compiler::Catalog;
    use intents_spec::{Address, Implementation, Intent, Interface};

    use super::blank_private_inputs;
    use crate::test_support::{TOKEN_TRANSFER, USDC};

    const PRIVATE_TRANSFER: &str =
        include_str!("../../../../definitions/chewing.glass/implementations/privacyRings/token/transfer.json");
    const CIRCUIT: &str = include_str!("../../../../definitions/chewing.glass/circuits/privacyRings/confidential.json");

    fn intent() -> String {
        format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"chewing.glass/token.transfer@^1","implementation":"chewing.glass/privacyRings.token.transfer@^1","inputs":{{"from":"7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU","to":"9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM","mint":"{USDC}","amount":"123456789","memo":null}}}}"#
        )
    }

    /// A private transfer's notes read the mint and the amount. The spender and the recipient are
    /// the recipe's accounts, which are public.
    #[test]
    fn a_private_transfer_hides_its_mint_and_amount() {
        let mut catalog = Catalog::default().with_publisher("chewing.glass", Address([7; 32])).compile_read_interfaces(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass/interfaces")),
        );
        let interface = catalog.compile_interface(TOKEN_TRANSFER).unwrap().bytes.clone();
        catalog.compile_circuit(CIRCUIT).unwrap();
        let implementation = catalog.compile_implementation(PRIVATE_TRANSFER).unwrap().bytes.clone();
        let whole = catalog.compile_intent(&intent()).unwrap().bytes;

        let interface = Interface::parse(&interface).unwrap();
        let implementation = Implementation::parse(&implementation).unwrap();
        assert_eq!(implementation.private_inputs(), Ok(0b1100));

        let mut blanked = whole.clone();
        blank_private_inputs(&mut blanked, &interface, &implementation).unwrap();

        let (whole, blanked) = (Intent::parse(&whole).unwrap(), Intent::parse(&blanked).unwrap());
        assert_eq!(blanked.input(intents_spec::Index::new(0)), whole.input(intents_spec::Index::new(0)));
        assert_eq!(blanked.input(intents_spec::Index::new(1)), whole.input(intents_spec::Index::new(1)));
        assert_eq!(blanked.input(intents_spec::Index::new(2)).unwrap(), [0; 32]);
        assert_eq!(blanked.input(intents_spec::Index::new(3)).unwrap(), [0; 8]);
        assert_eq!(blanked.input(intents_spec::Index::new(4)), whole.input(intents_spec::Index::new(4)));
    }
}
