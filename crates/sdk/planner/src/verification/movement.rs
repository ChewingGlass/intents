use intents_engine::Chain;
use intents_render::{base58, RenderError, Values};
use intents_spec::{Address, Interface, SpecError, ValueRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovementDirection {
    Gives,
    Gets,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MovementAmount {
    Stated(u128),
    /// The landed output of an earlier step, as the text names it. Its amount is not known yet.
    Chained(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedMovement {
    pub direction: MovementDirection,
    pub condition: usize,
    pub mint: Address,
    pub mint_reference: String,
    pub amount: MovementAmount,
    pub decimals: Option<u8>,
}

pub(super) fn movements<C: Chain>(
    values: &Values<'_, '_, C>,
    actor: Address,
) -> Result<Vec<ReviewedMovement>, RenderError> {
    let interface = values.recipe.interface();
    interface
        .post_conditions()?
        .iter()
        .enumerate()
        .map(|(condition, check)| {
            let check = check.decode()?;
            let (direction, movement) = match (check.outflow(), check.inflow()) {
                (Some(outflow), _) => (MovementDirection::Gives, outflow),
                (None, Some(inflow)) => (MovementDirection::Gets, inflow),
                (None, None) => return Ok(None),
            };

            if values.address(movement.owner)? != actor {
                return Ok(None);
            }

            let amount = match values.chained_bound(movement.amount) {
                Some(chained) => MovementAmount::Chained(chained.amount()?),
                None => MovementAmount::Stated(values.bound(movement.amount)?),
            };

            // A literal bound of zero states that nothing moves, such as `"max": "0"`.
            if amount == MovementAmount::Stated(0) && movement.amount.literal().is_some() {
                return Ok(None);
            }

            let mint = values.address(movement.mint)?;

            Ok(Some(ReviewedMovement {
                direction,
                condition,
                mint,
                mint_reference: reference(interface, movement.mint, &mint)?,
                amount,
                decimals: values.decimals(&mint).ok(),
            }))
        })
        .filter_map(Result::transpose)
        .collect()
}

fn reference(interface: &Interface<'_>, reference: ValueRef, mint: &Address) -> Result<String, SpecError> {
    let name = match reference {
        ValueRef::Input(input) => interface.inputs()?.get(usize::from(input)).map(|input| ("inputs", input.name)),
        ValueRef::Output(output) => {
            interface.outputs()?.get(usize::from(output)).map(|output| ("outputs", output.name))
        }
        ValueRef::None(_)
        | ValueRef::Payer(_)
        | ValueRef::Account(_)
        | ValueRef::Address(_)
        | ValueRef::ImplementationAddress(_)
        | ValueRef::Literal(_)
        | ValueRef::ImplementationLiteral(_)
        | ValueRef::Bumps(_)
        | ValueRef::ImplementationInput(_)
        | ValueRef::NestedCall(_) => None,
    };

    match name {
        Some((table, name)) => Ok(format!("{{{table}.{}}}", String::from_utf8_lossy(interface.text(name)?))),
        None => Ok(base58(mint)),
    }
}
