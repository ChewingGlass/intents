use sdp_intents_engine::Chain;
use sdp_intents_render::{base58, RenderError, Table, Values};
use sdp_intents_spec::{Address, Interface, SpecError, ValueRef, ValueSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovementDirection {
    Gives,
    Gets,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedMovement {
    pub direction: MovementDirection,
    pub condition: usize,
    pub mint: Address,
    pub mint_reference: String,
    pub amount: u128,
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

            if values.address(movement.owner, Table::Interface)? != actor {
                return Ok(None);
            }

            let amount = values.bound(movement.amount, Table::Interface)?;

            // A literal bound of zero states that nothing moves, such as `"max": "0"`.
            if amount == 0 && movement.amount.source == ValueSource::Literal {
                return Ok(None);
            }

            let mint = values.address(movement.mint, Table::Interface)?;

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
    let index = usize::from(reference.index);
    let name = match reference.source {
        ValueSource::Input => interface.inputs()?.get(index).map(|input| ("inputs", input.name)),
        ValueSource::Output => interface.outputs()?.get(index).map(|output| ("outputs", output.name)),
        ValueSource::None
        | ValueSource::Payer
        | ValueSource::Account
        | ValueSource::Address
        | ValueSource::Literal
        | ValueSource::Bumps
        | ValueSource::IntentInterface
        | ValueSource::IntentImplementation
        | ValueSource::ImplementationInput
        | ValueSource::StatedBuild => None,
    };

    match name {
        Some((table, name)) => Ok(format!("{{{table}.{}}}", String::from_utf8_lossy(interface.text(name)?))),
        None => Ok(base58(mint)),
    }
}
