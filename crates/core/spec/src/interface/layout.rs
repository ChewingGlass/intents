//! The parts of an interface that [`check_minor_successor`] compares, one entry each, with every value
//! that an entry names resolved to what it holds. A tool keeps the layout of each head in its version
//! lock, so it can check a later version of the same major without the earlier document.
//! [`InterfaceLayout::check_minor_successor`] is the same rule on two layouts, and the tests hold the
//! two forms to one answer.

use alloc::vec::Vec;

use bytemuck::bytes_of;

use super::compat::CompatError;
use super::entries::{InputFlags, InputV1, Rank};
use super::view::Interface;
use crate::{Check, SpecError, ValueRef};

/// One input: the parts that must stay at its position, its rank, which a later version can add
/// but not change, and whether it is optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputLayout<E> {
    pub entry: E,
    pub rank: Option<Rank>,
    pub optional: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceLayout<E> {
    pub flags: u8,
    pub inputs: Vec<InputLayout<E>>,
    pub outputs: Vec<E>,
    pub measured_outputs: Vec<E>,
    pub post_conditions: Vec<E>,
}

impl InterfaceLayout<Vec<u8>> {
    /// The layout of `interface`, each entry as the bytes that the rule compares.
    pub fn of(interface: &Interface<'_>) -> Result<Self, SpecError> {
        let resolver = Resolver { interface };

        Ok(Self {
            flags: interface.fixed().flags.bits(),
            inputs: interface.inputs()?.iter().map(|input| resolver.input(input)).collect::<Result<_, _>>()?,
            outputs: interface.outputs()?.iter().map(|output| resolver.output(output)).collect::<Result<_, _>>()?,
            measured_outputs: interface
                .measured_outputs()?
                .iter()
                .map(|measured| {
                    let parts = [resolver.text(measured.name)?, bytes_of(&measured.value_type).to_vec()];

                    resolver.joined(&parts, measured.amount_mint()?)
                })
                .collect::<Result<_, _>>()?,
            post_conditions: interface
                .post_conditions()?
                .iter()
                .map(|post_condition| resolver.post_condition(post_condition))
                .collect::<Result<_, _>>()?,
        })
    }
}

impl<E> InterfaceLayout<E> {
    /// The same layout with each entry mapped, such as to a digest of its bytes.
    pub fn map<F>(self, entry: impl Fn(E) -> F) -> InterfaceLayout<F> {
        let inputs = self.inputs.into_iter().map(|input| InputLayout {
            entry: entry(input.entry),
            rank: input.rank,
            optional: input.optional,
        });

        InterfaceLayout {
            flags: self.flags,
            inputs: inputs.collect(),
            outputs: self.outputs.into_iter().map(&entry).collect(),
            measured_outputs: self.measured_outputs.into_iter().map(&entry).collect(),
            post_conditions: self.post_conditions.into_iter().map(&entry).collect(),
        }
    }
}

impl<E: PartialEq> InterfaceLayout<E> {
    /// [`check_minor_successor`] of the versions that `self` and `later` are the layouts of, for two
    /// versions of one id and one major in order.
    pub fn check_minor_successor(&self, later: &Self) -> Result<(), CompatError> {
        let kept_input = |earlier: &InputLayout<E>, later: &InputLayout<E>| {
            earlier.entry == later.entry && earlier.rank.is_none_or(|rank| later.rank == Some(rank))
        };
        let added = later.inputs.get(self.inputs.len()..).unwrap_or_default();

        check(self.flags == later.flags, CompatError::Flags)?;
        check(
            prefix(&self.inputs, &later.inputs, kept_input) && added.iter().all(|input| input.optional),
            CompatError::Inputs,
        )?;
        check(self.outputs == later.outputs, CompatError::Outputs)?;
        check(prefix(&self.measured_outputs, &later.measured_outputs, PartialEq::eq), CompatError::MeasuredOutputs)?;
        check(prefix(&self.post_conditions, &later.post_conditions, PartialEq::eq), CompatError::PostConditions)
    }
}

fn prefix<T>(earlier: &[T], later: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    later.len() >= earlier.len() && earlier.iter().zip(later).all(|(first, second)| same(first, second))
}

fn check(holds: bool, error: CompatError) -> Result<(), CompatError> {
    match holds {
        true => Ok(()),
        false => Err(error),
    }
}

/// Writes entries as the bytes that the rule compares: each part with its length before it.
struct Resolver<'i, 'a> {
    interface: &'i Interface<'a>,
}

impl Resolver<'_, '_> {
    fn text(&self, text: crate::Text) -> Result<Vec<u8>, SpecError> {
        Ok(self.interface.text(text)?.to_vec())
    }

    /// An address or a literal by what it holds, and any other value by its reference.
    fn value(&self, value: ValueRef) -> Result<Vec<u8>, SpecError> {
        Ok(match value {
            ValueRef::Address(index) => [&[0][..], &self.interface.entry(index)?.0].concat(),
            ValueRef::Literal(index) => {
                let literal = self.interface.entry(index)?;

                [&[1][..], bytes_of(&literal.value_type), &self.text(literal.bytes)?].concat()
            }
            other @ (ValueRef::None(_)
            | ValueRef::Input(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Bumps(_)
            | ValueRef::NestedCall(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::ImplementationLiteral(_)) => [&[2][..], bytes_of(&other)].concat(),
        })
    }

    fn joined(&self, parts: &[Vec<u8>], unit: ValueRef) -> Result<Vec<u8>, SpecError> {
        let unit = self.value(unit)?;

        Ok(parts.iter().chain([&unit]).flat_map(|part| framed(part)).collect())
    }

    fn input(&self, input: &InputV1) -> Result<InputLayout<Vec<u8>>, SpecError> {
        let changeable = InputFlags::NO_EFFECT | InputFlags::RANK_HIGHER | InputFlags::RANK_LOWER;
        let fixed_flags = (input.flags.bits() & !changeable.bits()).to_le_bytes().to_vec();
        let parts = [self.text(input.name)?, bytes_of(&input.value_type).to_vec(), fixed_flags];

        Ok(InputLayout {
            entry: self.joined(&parts, input.amount_mint()?)?,
            rank: input.rank()?,
            optional: input.optional(),
        })
    }

    fn output(&self, output: &super::entries::OutputV1) -> Result<Vec<u8>, SpecError> {
        let parts = [self.text(output.name)?, bytes_of(&output.value_type).to_vec(), bytes_of(&output.flags).to_vec()];

        self.joined(&parts, output.amount_mint()?)
    }

    fn post_condition(&self, post_condition: &crate::PostConditionV1) -> Result<Vec<u8>, SpecError> {
        let decoded = post_condition.decode()?;
        if let Check::InvokesOnly { .. } = decoded {
            return Ok(bytes_of(post_condition).to_vec());
        }

        let kind = [decoded.kind().code()];
        let values = decoded.addresses().chain(decoded.amount()).map(|value| self.value(value));

        core::iter::once(Ok(kind.to_vec())).chain(values).try_fold(Vec::new(), |mut bytes, part| {
            bytes.extend(framed(&part?));

            Ok(bytes)
        })
    }
}

/// `part` with its length before it, so two entries with other parts never share their bytes.
fn framed(part: &[u8]) -> Vec<u8> {
    let len = u32::try_from(part.len()).unwrap_or(u32::MAX);

    [&len.to_le_bytes()[..], part].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interface::check_minor_successor;
    use crate::test_support::InterfaceFixture;
    use crate::wire::PodU16;
    use crate::{InputMode, ValueType};

    fn built(mut fixture: InterfaceFixture, minor: u16) -> Vec<u8> {
        fixture.version.minor = PodU16::new(minor);

        fixture.build()
    }

    fn input(fixture: &mut InterfaceFixture, name: &[u8], optional: bool) -> InputV1 {
        let name = fixture.text(name);
        let value_type = ValueType { base: crate::BaseType::String, array: false };

        InputV1::new(name, value_type, InputMode { signer: false, optional }, crate::Display::PLAIN)
    }

    /// The rule on the documents and the rule on their layouts give one answer.
    fn same_answer(earlier: &[u8], later: &[u8]) -> Result<(), CompatError> {
        let (earlier, later) = (Interface::parse(earlier).unwrap(), Interface::parse(later).unwrap());
        let on_documents = check_minor_successor(&earlier, &later);
        let layouts = (InterfaceLayout::of(&earlier).unwrap(), InterfaceLayout::of(&later).unwrap());
        assert_eq!(layouts.0.check_minor_successor(&layouts.1), on_documents);

        on_documents
    }

    #[test]
    fn a_layout_takes_an_added_optional_input_and_refuses_a_changed_one() {
        let earlier = built(InterfaceFixture::token_transfer(), 0);
        let with = |renamed: bool| {
            let mut later = InterfaceFixture::token_transfer();
            let note = input(&mut later, b"note", true);
            later.inputs.push(note);
            if renamed {
                let name = later.text(b"sender");
                later.inputs[0].name = name;
            }

            built(later, 1)
        };

        assert_eq!(same_answer(&earlier, &with(false)), Ok(()));
        assert_eq!(same_answer(&earlier, &with(true)), Err(CompatError::Inputs));
    }

    /// The documents of these cases do not parse in one fixture, so the layouts stand for them.
    #[test]
    fn a_layout_refuses_an_added_required_input_and_a_changed_rank() {
        let input = |entry: u8, rank, optional| InputLayout { entry: [entry], rank, optional };
        let layout = |inputs| InterfaceLayout {
            flags: 0,
            inputs,
            outputs: Vec::new(),
            measured_outputs: Vec::new(),
            post_conditions: Vec::new(),
        };
        let earlier = layout(alloc::vec![input(1, None, false)]);
        let ranked = |rank| layout(alloc::vec![input(1, Some(rank), false)]);

        assert_eq!(
            earlier.check_minor_successor(&layout(alloc::vec![input(1, None, false), input(2, None, true)])),
            Ok(())
        );
        assert_eq!(
            earlier.check_minor_successor(&layout(alloc::vec![input(1, None, false), input(2, None, false)])),
            Err(CompatError::Inputs)
        );
        assert_eq!(earlier.check_minor_successor(&ranked(Rank::Higher)), Ok(()));
        assert_eq!(ranked(Rank::Higher).check_minor_successor(&ranked(Rank::Lower)), Err(CompatError::Inputs));
        assert_eq!(ranked(Rank::Higher).check_minor_successor(&earlier), Err(CompatError::Inputs));
        assert_eq!(earlier.check_minor_successor(&layout(Vec::new())), Err(CompatError::Inputs));
    }

    #[test]
    fn a_layout_takes_an_added_postcondition_and_refuses_a_dropped_one() {
        let earlier = built(InterfaceFixture::token_transfer(), 0);
        let mut tightened = InterfaceFixture::token_transfer();
        let first = *tightened.post_conditions.first().unwrap();
        tightened.post_conditions.push(first);
        let mut dropped = InterfaceFixture::token_transfer();
        dropped.post_conditions.clear();

        assert_eq!(same_answer(&earlier, &built(tightened, 1)), Ok(()));
        assert_eq!(same_answer(&earlier, &built(dropped, 1)), Err(CompatError::PostConditions));
    }
}
