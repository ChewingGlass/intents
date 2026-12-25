//! The postconditions of an intent, the interface's then the implementation's, with their values
//! resolved, and the signer inputs that the standing rule of `DESIGN.md`, 4.5, rule 3 reads: no
//! authority of a signer input's accounts changes. The planner checks them in simulation, and the
//! registry's guards check them onchain, so both read them from here.

use intents_spec::wire::{IndexSet, Inputs};
use intents_spec::PostConditionV1;
use intents_spec::{Address, AmountRef, Check, Index, InputSource, ValueRef};

use crate::borsh::unsigned;
use crate::value::{Context, Outputs, TypedBytes};
use crate::{Chain, EngineError, NoAccounts, Recipe};

/// A postcondition with its values resolved.
pub type Condition = Check<Address, u128>;

impl<'a> Recipe<'a> {
    /// `outputs` holds the interface's outputs in borsh, as a builder returns them.
    #[cfg(not(target_os = "solana"))]
    pub fn conditions<'r>(
        &'r self,
        outputs: &'r [u8],
    ) -> Result<impl Iterator<Item = Result<Condition, EngineError>> + 'r, EngineError> {
        let interface = self.interface().post_conditions()?.iter();
        let implementation = self.implementation().implementation_post_conditions()?.iter();
        let context = self.condition_context(outputs);
        let mut read = ReadOnce::default();

        Ok(interface.chain(implementation).map(move |check| context.condition(check, &mut read)))
    }

    /// The conditions that a check onchain enforces: each one that reads no private input, because
    /// the registry never sees a private value (`crate::private`). The spender's wallet checks
    /// the others against the spend it builds.
    pub fn onchain_conditions<'r>(
        &'r self,
        outputs: &'r [u8],
    ) -> Result<impl Iterator<Item = Result<Condition, EngineError>> + 'r, EngineError> {
        let private = self.private_inputs()?;
        let interface = self.interface().post_conditions()?.iter();
        let implementation = self.implementation().implementation_post_conditions()?.iter();
        let context = self.condition_context(outputs);
        let mut read = ReadOnce::default();

        Ok(interface
            .chain(implementation)
            .filter(move |check| !reads_private(check, private))
            .map(move |check| context.condition(check, &mut read)))
    }

    /// A context that reads `outputs`, the interface's outputs as a builder returned them.
    pub(crate) fn condition_context<'r>(&'r self, outputs: &'r [u8]) -> Context<'r, NoAccounts> {
        Context { outputs: Outputs::Returned(outputs), ..self.address_context() }
    }

    /// The address of each signer input that the intent holds, in interface order. An optional
    /// signer that the intent leaves out names no signer. Every rule about the signer inputs reads
    /// them here.
    pub fn present_signer_inputs(
        &self,
    ) -> Result<impl Iterator<Item = Result<Address, EngineError>> + '_, EngineError> {
        Ok(self.present_signers()?.map(|signer| signer.map(|signer| signer.address)))
    }

    /// The addresses that sign the intent: `signer_inputs`, which [`Recipe::present_signer_inputs`]
    /// gives, then the rent payer. A planner's recipe without payers holds the default address,
    /// which names no rent payer.
    ///
    /// allow-verbose: the role rule of every span check reads this set, and DESIGN.md 4.6 states it.
    /// An entry of such an address may add the signer role, and no entry may drop one
    /// ([`intents_spec::AccountRole::admits`]). The builder library gives each of its entries the
    /// signer role. A Vector `Passthrough` signs the authority and each signer of the outer
    /// transaction at each entry. In another inner span the caller sets each role, so a signer input
    /// may sign any entry. The rule never adds the writable role. A guarded rent payer stays in
    /// funder slots at each entry, and the postconditions guard the signer inputs.
    pub fn signing_addresses<'s>(&'s self, signer_inputs: &'s [Address]) -> impl Iterator<Item = &'s Address> + 's {
        let rent = Some(self.payers().rent).filter(|rent| **rent != Address::default());

        signer_inputs.iter().chain(rent)
    }

    /// Whether [`Recipe::signing_addresses`] holds `address`.
    pub fn signs_intent(&self, address: &Address) -> Result<bool, EngineError> {
        if self.signing_addresses(&[]).any(|signer| signer == address) {
            return Ok(true);
        }

        self.present_signer_inputs()?.try_fold(false, |found, signer| Ok(found || signer? == *address))
    }

    /// [`Recipe::present_signer_inputs`], with each signer's input index in the interface.
    pub fn present_signers(
        &self,
    ) -> Result<impl Iterator<Item = Result<PresentSigner, EngineError>> + '_, EngineError> {
        let inputs = self.interface().inputs()?;
        let signers = inputs.iter().zip(0u8..).filter(|(input, _)| input.signer());
        let present = move |(input, index): (&intents_spec::InputV1, u8)| {
            let bytes = self.intent().input(Index::<Inputs>::new(index).into())?;
            let address = match (input.optional(), bytes.split_first()) {
                (false, _) => to_address(bytes).map(Some),
                (true, Some((0, []))) => Ok(None),
                (true, Some((1, value))) => to_address(value).map(Some),
                (true, _) => Err(EngineError::BadCondition),
            };

            let kind = match self.interface().input_source(Index::new(index))? {
                Some(InputSource::New(_)) => SignerKind::NewAccount,
                Some(InputSource::From { .. } | InputSource::Default { .. }) | None => SignerKind::Authority,
            };

            address.map(|address| address.map(|address| PresentSigner { index, address, kind }))
        };

        Ok(signers.map(present).filter_map(Result::transpose))
    }
}

/// A signer input that the intent holds: its index among the interface's inputs, and its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentSigner {
    pub index: u8,
    pub address: Address,
    pub kind: SignerKind,
}

/// What the interface declares a signer input to be. A balance does not tell, because a wallet can
/// hold nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignerKind {
    /// A wallet, or another key that holds authority.
    Authority,
    /// An account that the step creates, from an input that the interface marks `new`.
    NewAccount,
}

impl<'r, C: Chain> Context<'r, C> {
    /// `read` holds the values that the conditions before this one read.
    pub(crate) fn condition(&self, check: &PostConditionV1, read: &mut ReadOnce<'r>) -> Result<Condition, EngineError> {
        let mut address = |value: ValueRef| {
            let named = once(&mut read.addresses, value, || {
                value.address_ref().ok_or(EngineError::BadCondition)?;
                self.address(value)
            });

            named.copied()
        };
        let mut bound = |value| once(&mut read.bounds, value, || self.bound(value));

        Ok(match check.decode()? {
            Check::Outflow { from, mint, max } => {
                Check::Outflow { from: address(from)?, mint: address(mint)?, max: bound(max)? }
            }
            Check::Inflow { to, mint, min } => {
                Check::Inflow { to: address(to)?, mint: address(mint)?, min: bound(min)? }
            }
            Check::NoOtherOutflows { from } => Check::NoOtherOutflows { from: address(from)? },
            Check::InvokesOnly { programs } => Check::InvokesOnly { programs },
            Check::Delegates { from, mint, to, max } => {
                Check::Delegates { from: address(from)?, mint: address(mint)?, to: address(to)?, max: bound(max)? }
            }
            Check::NoDelegate { from, mint } => Check::NoDelegate { from: address(from)?, mint: address(mint)? },
            Check::Closes { from, mint } => Check::Closes { from: address(from)?, mint: address(mint)? },
        })
    }

    /// A postcondition names an address by an input, an output, a payer, an account, or an entry of
    /// the address table of the document that states it.
    pub(crate) fn condition_address(&self, value: ValueRef) -> Result<Address, EngineError> {
        value.address_ref().ok_or(EngineError::BadCondition)?;

        self.address(value).copied()
    }

    /// An unsigned integer input, output, or literal of the document that states the check.
    fn bound(&self, value: ValueRef) -> Result<u128, EngineError> {
        let typed = match value.amount_ref().ok_or(EngineError::BadCondition)? {
            AmountRef::Input(input) => {
                let input = self.documents.input(input.into()).map_err(|_| EngineError::BadCondition)?;
                let bytes = input.present().ok_or(EngineError::BadCondition)?;

                TypedBytes { value_type: input.declaration.value_type()?, bytes }
            }
            AmountRef::Output(output) => self.returned_output(output)?,
            AmountRef::Literal(literal) => {
                return self.documents.interface.literal_amount(literal).map_err(|_| EngineError::BadCondition);
            }
            AmountRef::ImplementationLiteral(literal) => {
                return self.documents.implementation.literal_amount(literal).map_err(|_| EngineError::BadCondition);
            }
        };

        if typed.value_type.array {
            return Err(EngineError::BadCondition);
        }

        unsigned(typed.value_type.base, typed.bytes).ok_or(EngineError::BadCondition)
    }
}

/// The values that the conditions of one recipe read, each read once. The conditions name few
/// values, so a short table holds them, and a value past the table is read again.
#[derive(Default)]
pub(crate) struct ReadOnce<'r> {
    addresses: [Option<Read<&'r Address>>; 4],
    bounds: [Option<Read<u128>>; 2],
}

#[derive(Clone, Copy)]
struct Read<T> {
    value: ValueRef,
    read: T,
}

fn once<T: Copy>(
    table: &mut [Option<Read<T>>],
    value: ValueRef,
    read: impl FnOnce() -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    if let Some(known) = table.iter().flatten().find(|known| known.value == value) {
        return Ok(known.read);
    }

    let fresh = read()?;

    if let Some(slot) = table.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(Read { value, read: fresh });
    }

    Ok(fresh)
}

fn to_address(bytes: &[u8]) -> Result<Address, EngineError> {
    bytes.try_into().map(Address).map_err(|_| EngineError::BadCondition)
}

/// Whether a postcondition reads an input that `private` marks.
fn reads_private(check: &PostConditionV1, private: IndexSet<Inputs>) -> bool {
    if private.is_empty() {
        return false;
    }

    let Ok(check) = check.decode() else { return false };

    check.addresses().chain(check.amount()).any(|value| crate::private::is_private(value, private))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    /// The interface's postconditions, then the implementation's, and the signer input `from` that
    /// rule 3 reads.
    #[test]
    fn resolves_the_conditions_of_a_transfer() {
        let compiled = Compiled::compile(SYSTEM_TRANSFER, INTENT_SYSTEM_TRANSFER);
        let recipe = compiled.recipe().unwrap();

        let conditions: Vec<_> = recipe.conditions(&[]).unwrap().collect::<Result<_, _>>().unwrap();

        assert_eq!(
            conditions,
            [
                Condition::Outflow { from: address(FROM), mint: Address::default(), max: 250_000_000 },
                Condition::NoOtherOutflows { from: address(FROM) },
                Condition::Inflow { to: address(TO), mint: Address::default(), min: 250_000_000 },
            ]
        );
        assert_eq!(recipe.present_signer_inputs().unwrap().collect::<Result<Vec<_>, _>>().unwrap(), [address(FROM)]);
    }

    /// An interface postcondition reads the interface's address table. The implementation's table
    /// holds another address at the same index, and it cannot change what the interface names.
    #[test]
    fn an_implementation_table_cannot_redirect_an_interface_postcondition() {
        let wrapped_sol = "So11111111111111111111111111111111111111112";
        let interface =
            TOKEN_TRANSFER.replace(r#""mint": "{inputs.mint}", "max""#, &format!(r#""mint": "{wrapped_sol}", "max""#));
        let compiled = Compiled::compile_with_interface(&interface, SYSTEM_TRANSFER, INTENT_SYSTEM_TRANSFER);
        let recipe = compiled.recipe().unwrap();
        let implementation_first = recipe.implementation().implementation_addresses().unwrap()[0];

        let conditions: Vec<_> = recipe.conditions(&[]).unwrap().collect::<Result<_, _>>().unwrap();

        assert_eq!(recipe.interface().addresses().unwrap(), [address(wrapped_sol)]);
        assert_ne!(implementation_first, address(wrapped_sol));
        assert_eq!(
            conditions.first(),
            Some(&Condition::Outflow { from: address(FROM), mint: address(wrapped_sol), max: 250_000_000 })
        );
    }

    /// An optional signer that the intent holds signs as a required one, so rule 3 keeps its
    /// authorities too, and an absent one names no signer (F32).
    #[test]
    fn rule_3_keeps_the_authorities_of_a_present_optional_signer() {
        let interface = TOKEN_TRANSFER.replace(
            r#"{ "name": "memo", "type": "string", "optional": true }"#,
            r#"{ "name": "cosigner", "type": "address", "signer": true, "optional": true }"#,
        );
        // A remote recipe uses every input, so the intent may hold the optional signer.
        let implementation = r#"{ "spec": "intents@1", "kind": "implementation", "id": "chewing.glass/remote-transfer",
          "version": "1.0.0", "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
          "implements": "chewing.glass/token.transfer@^1", "message": "transfer {inputs.amount} of {inputs.mint} to {inputs.to}",
          "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
          "postConditions": [{ "invokesOnly": ["11111111111111111111111111111111"] }] }"#;
        let intent = INTENT_SYSTEM_TRANSFER
            .replace("chewing.glass/system.token.transfer@^1", "chewing.glass/remote-transfer@^1");
        let cosigner = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWN";
        let with =
            intent.replace(r#""amount": "250000000""#, &format!(r#""amount": "250000000", "cosigner": "{cosigner}""#));
        let rule_3 = |intent: &str| {
            let compiled = Compiled::compile_with_interface(&interface, implementation, intent);
            let recipe = compiled.recipe().unwrap();
            let owners: Vec<_> = recipe.present_signer_inputs().unwrap().collect::<Result<_, _>>().unwrap();

            owners
        };

        assert_eq!(rule_3(&with), [address(FROM), address(cosigner)]);
        assert_eq!(rule_3(&intent), [address(FROM)]);
    }
}
