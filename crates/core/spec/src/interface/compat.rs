//! Which later version of an interface can follow an earlier one in the same major (`DESIGN.md`,
//! 4.8). An implementation binds the interface's inputs and outputs by position, and one that
//! implements `^1.2` binds every later 1.x. So a later version keeps every input, output, measured
//! output, and postcondition at its position. It adds only optional inputs, measured outputs, and
//! postconditions, which tighten the guarantees. Input sources and `"affects": false` change no
//! check, so a minor version can add or change them. A minor version can add an input's rank,
//! but not change or drop one.
//!
//! The registry runs [`check_minor_successor`] when it publishes an interface, against the versions
//! on each side of the new one, and the compiler runs it against the catalog.

use super::entries::{InputFlags, InputV1, MeasuredOutputV1, OutputV1};
use super::view::Interface;
use crate::{Check, PostConditionV1, SpecError, ValueRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompatError {
    Spec(SpecError),
    /// The two versions are of other ids, of other majors, or not in order.
    NotSuccessor,
    /// An earlier input is not at its position with its name, type, and flags, or an added input is
    /// not optional.
    Inputs,
    /// The outputs differ. An implementation returns each output, so a minor version adds none.
    Outputs,
    MeasuredOutputs,
    PostConditions,
    /// The read flag differs.
    Flags,
}

impl From<SpecError> for CompatError {
    fn from(error: SpecError) -> Self {
        Self::Spec(error)
    }
}

#[cfg(not(target_os = "solana"))]
impl core::fmt::Display for CompatError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let text = match self {
            Self::Spec(error) => return error.fmt(f),
            Self::NotSuccessor => "the versions are not of one id and one major, in order",
            Self::Inputs => "an earlier input moved or changed, or an added input is not optional",
            Self::Outputs => "the outputs changed",
            Self::MeasuredOutputs => "an earlier measured output moved or changed",
            Self::PostConditions => "an earlier postcondition moved or changed",
            Self::Flags => "the read flag changed",
        };

        f.write_str(text)
    }
}

/// `later` follows `earlier` in one major without moving anything that an implementation binds.
pub fn check_minor_successor(earlier: &Interface<'_>, later: &Interface<'_>) -> Result<(), CompatError> {
    let (first, second) = (earlier.id(), later.id());
    let successor = first.publisher == second.publisher
        && first.name_hash == second.name_hash
        && first.version.major == second.version.major
        && first.version < second.version;

    if !successor {
        return Err(CompatError::NotSuccessor);
    }

    if earlier.fixed().flags != later.fixed().flags {
        return Err(CompatError::Flags);
    }

    let pair = Pair { earlier, later };
    let (earlier_inputs, later_inputs) = (earlier.inputs()?, later.inputs()?);
    let added_optional = later_inputs.get(earlier_inputs.len()..).unwrap_or_default().iter().all(InputV1::optional);

    check(pair.prefix(earlier_inputs, later_inputs, Pair::same_input)? && added_optional, CompatError::Inputs)?;

    let (earlier_outputs, later_outputs) = (earlier.outputs()?, later.outputs()?);
    let same_outputs = earlier_outputs.len() == later_outputs.len()
        && pair.prefix(earlier_outputs, later_outputs, Pair::same_output)?;
    check(same_outputs, CompatError::Outputs)?;

    let measured = pair.prefix(earlier.measured_outputs()?, later.measured_outputs()?, Pair::same_measured)?;
    check(measured, CompatError::MeasuredOutputs)?;

    let post_conditions =
        pair.prefix(earlier.post_conditions()?, later.post_conditions()?, Pair::same_post_condition)?;
    check(post_conditions, CompatError::PostConditions)
}

fn check(holds: bool, error: CompatError) -> Result<(), CompatError> {
    match holds {
        true => Ok(()),
        false => Err(error),
    }
}

/// Two versions, whose entries name values by index into tables that can grow, so two entries
/// compare by the values that they name.
#[derive(Clone, Copy)]
struct Pair<'e, 'l> {
    earlier: &'e Interface<'e>,
    later: &'l Interface<'l>,
}

impl Pair<'_, '_> {
    /// Each earlier entry is the later entry at its position.
    fn prefix<T>(
        self,
        earlier: &[T],
        later: &[T],
        same: impl Fn(Self, &T, &T) -> Result<bool, SpecError>,
    ) -> Result<bool, SpecError> {
        if later.len() < earlier.len() {
            return Ok(false);
        }

        earlier.iter().zip(later).try_fold(true, |holds, (first, second)| Ok(holds && same(self, first, second)?))
    }

    fn same_text(self, first: crate::Text, second: crate::Text) -> Result<bool, SpecError> {
        Ok(self.earlier.text(first)? == self.later.text(second)?)
    }

    /// A minor version can add a rank, but it cannot change or drop one, because a client that
    /// ranked by it would then pick other routes.
    fn same_input(self, first: &InputV1, second: &InputV1) -> Result<bool, SpecError> {
        let changeable = InputFlags::NO_EFFECT | InputFlags::RANK_HIGHER | InputFlags::RANK_LOWER;
        let fixed_flags = |input: &InputV1| input.flags.bits() & !changeable.bits();
        let rank_kept = match first.rank()? {
            None => true,
            Some(rank) => second.rank()? == Some(rank),
        };

        Ok(self.same_text(first.name, second.name)?
            && first.value_type == second.value_type
            && fixed_flags(first) == fixed_flags(second)
            && rank_kept
            && self.same_value(first.amount_mint()?, second.amount_mint()?)?)
    }

    fn same_output(self, first: &OutputV1, second: &OutputV1) -> Result<bool, SpecError> {
        Ok(self.same_text(first.name, second.name)?
            && first.value_type == second.value_type
            && first.flags == second.flags
            && self.same_value(first.amount_mint()?, second.amount_mint()?)?)
    }

    fn same_measured(self, first: &MeasuredOutputV1, second: &MeasuredOutputV1) -> Result<bool, SpecError> {
        Ok(self.same_text(first.name, second.name)?
            && first.value_type == second.value_type
            && self.same_value(first.amount_mint()?, second.amount_mint()?)?)
    }

    fn same_post_condition(self, first: &PostConditionV1, second: &PostConditionV1) -> Result<bool, SpecError> {
        let (first, second) = (first.decode()?, second.decode()?);

        if let (Check::InvokesOnly { programs: first }, Check::InvokesOnly { programs: second }) = (first, second) {
            return Ok(first == second);
        }

        let mut values = first.addresses().zip(second.addresses()).chain(first.amount().zip(second.amount()));

        values.try_fold(first.kind() == second.kind(), |holds, (first, second)| {
            Ok(holds && self.same_value(first, second)?)
        })
    }

    /// An address or a literal compares by what it holds, and any other value by its index.
    fn same_value(self, first: ValueRef, second: ValueRef) -> Result<bool, SpecError> {
        match (first, second) {
            (ValueRef::Address(first), ValueRef::Address(second)) => {
                let earlier = self.earlier.entry(first).ok();

                Ok(earlier.is_some() && earlier == self.later.entry(second).ok())
            }
            (ValueRef::Literal(first), ValueRef::Literal(second)) => {
                let (Ok(first), Ok(second)) = (self.earlier.entry(first), self.later.entry(second)) else {
                    return Ok(false);
                };

                Ok(first.value_type == second.value_type && self.same_text(first.bytes, second.bytes)?)
            }
            (first, second) => Ok(first == second),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::InterfaceFixture;
    use crate::wire::PodU16;
    use crate::{InputV1, ValueType};

    fn at_minor(mut fixture: InterfaceFixture, minor: u16) -> Vec<u8> {
        fixture.version.minor = PodU16::new(minor);

        fixture.build()
    }

    fn follows(earlier: &[u8], later: &[u8]) -> Result<(), CompatError> {
        check_minor_successor(&Interface::parse(earlier).unwrap(), &Interface::parse(later).unwrap())
    }

    fn input(fixture: &mut InterfaceFixture, name: &[u8], optional: bool) -> InputV1 {
        let name = fixture.text(name);
        let value_type = ValueType { base: crate::BaseType::String, array: false };

        InputV1::new(name, value_type, crate::InputMode { signer: false, optional }, crate::Display::PLAIN)
    }

    #[test]
    fn a_minor_version_adds_optional_inputs_and_postconditions() {
        let earlier = at_minor(InterfaceFixture::token_transfer(), 0);
        let mut later = InterfaceFixture::token_transfer();
        let note = input(&mut later, b"note", true);
        later.inputs.push(note);
        let tightened = *later.post_conditions.first().unwrap();
        later.post_conditions.push(tightened);

        assert_eq!(follows(&earlier, &at_minor(InterfaceFixture::token_transfer(), 1)), Ok(()));
        assert_eq!(follows(&earlier, &at_minor(later, 1)), Ok(()));
    }

    /// Before the check, a minor version could swap two inputs, and every implementation of the
    /// interface then passed each value where the other belongs.
    #[test]
    fn a_minor_version_keeps_every_input_at_its_position() {
        let earlier = at_minor(InterfaceFixture::token_transfer(), 0);

        let mut swapped = InterfaceFixture::token_transfer();
        swapped.inputs.swap(0, 1);
        swapped.display = swapped.text(b"Send {i3} {i2} to {i0}");
        assert_eq!(follows(&earlier, &at_minor(swapped, 1)), Err(CompatError::Inputs));

        let mut inserted = InterfaceFixture::token_transfer();
        let note = input(&mut inserted, b"note", true);
        inserted.inputs.insert(0, note);
        inserted.inputs[4].display =
            crate::wire::Checked::new(crate::Display::Amount { mint: ValueRef::Input(crate::Index::new(3)) });
        inserted.display = inserted.text(b"Send {i4} {i3} to {i2}");
        assert_eq!(follows(&earlier, &at_minor(inserted, 1)), Err(CompatError::Inputs));

        let mut required = InterfaceFixture::token_transfer();
        let note = input(&mut required, b"note", false);
        required.inputs.push(note);
        required.display = required.text(b"Send {i3} {i2} to {i1} with {i5}");
        assert_eq!(follows(&earlier, &at_minor(required, 1)), Err(CompatError::Inputs));

        let mut loosened = InterfaceFixture::token_transfer();
        loosened.post_conditions.remove(1);
        assert_eq!(follows(&earlier, &at_minor(loosened, 1)), Err(CompatError::PostConditions));
    }

    /// An optional output starts with an option tag, so a client of the earlier version reads the
    /// value at the wrong byte.
    #[test]
    fn a_minor_version_keeps_an_output_present_or_optional() {
        let with_output = |optional: bool, minor| {
            let mut fixture = InterfaceFixture::token_transfer();
            let name = fixture.text(b"receipt");
            let value_type = ValueType { base: crate::BaseType::String, array: false };
            fixture.outputs.push(OutputV1::new(name, value_type, optional, crate::Display::PLAIN));

            at_minor(fixture, minor)
        };

        assert_eq!(follows(&with_output(true, 0), &with_output(true, 1)), Ok(()));
        assert_eq!(follows(&with_output(false, 0), &with_output(true, 1)), Err(CompatError::Outputs));
        assert_eq!(follows(&with_output(true, 0), &with_output(false, 1)), Err(CompatError::Outputs));
    }

    #[test]
    fn only_a_later_version_of_the_same_major_follows() {
        let earlier = at_minor(InterfaceFixture::token_transfer(), 1);
        let mut next_major = InterfaceFixture::token_transfer();
        next_major.version.major = PodU16::new(2);

        assert_eq!(follows(&earlier, &at_minor(InterfaceFixture::token_transfer(), 0)), Err(CompatError::NotSuccessor));
        assert_eq!(follows(&earlier, &next_major.build()), Err(CompatError::NotSuccessor));
    }

    #[test]
    fn a_minor_version_adds_a_rank_and_keeps_it() {
        let ranked = |rank: Option<crate::Rank>, minor| {
            let mut fixture = InterfaceFixture::token_transfer();
            let amount = &mut fixture.inputs[3];
            *amount = rank.map_or(*amount, |rank| amount.ranked(rank));

            at_minor(fixture, minor)
        };
        let follows = |earlier: &[u8], later: &[u8]| {
            check_minor_successor(
                &Interface::parse_published(earlier).unwrap(),
                &Interface::parse_published(later).unwrap(),
            )
        };
        let (higher, lower) = (Some(crate::Rank::Higher), Some(crate::Rank::Lower));

        assert_eq!(follows(&ranked(None, 0), &ranked(higher, 1)), Ok(()));
        assert_eq!(follows(&ranked(higher, 0), &ranked(higher, 1)), Ok(()));
        assert_eq!(follows(&ranked(higher, 0), &ranked(None, 1)), Err(CompatError::Inputs));
        assert_eq!(follows(&ranked(higher, 0), &ranked(lower, 1)), Err(CompatError::Inputs));
    }
}
