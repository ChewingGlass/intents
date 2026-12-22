//! The sentence of each postcondition. The spec words each kind from its arguments, so no document
//! can state more than its check covers (`DESIGN.md`, 4.1, "Guarantees").
//!
//! Each sentence states only what the registry's guards check (`intents-guards`). A bound holds on the
//! accounts that the intent's instructions can change, so a sentence about the state of accounts,
//! such as a delegate, names the accounts that the intent writes. The guards of a remote build do not
//! check an account of a kind that they do not know, so a sentence that counts accounts by kind names
//! the known kinds, and the list ends with [`REMOTE_BUILD`].

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::values::mint::{NATIVE_MINT, NATIVE_MINT_DECIMALS};
use intents_spec::wire::ImplementationAddresses;
use intents_spec::PostConditionV1;
use intents_spec::{Address, Check, Range, RecipeKind, SpecError, ValueRef, REGISTRY_PROGRAM};

use crate::chained::ChainedText;
use crate::template::{base58, with_decimals};
use crate::values::Values;
use crate::RenderError;

/// The programs that an `invokesOnly` sentence names by name. Any other program prints as its
/// address.
const PROGRAM_NAMES: [(&str, &str); 9] = [
    ("11111111111111111111111111111111", "the System program"),
    ("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "the SPL Token program"),
    ("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb", "the Token-2022 program"),
    ("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL", "the Associated Token program"),
    ("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr", "the Memo program"),
    ("Stake11111111111111111111111111111111111111", "the Stake program"),
    ("BPFLoaderUpgradeab1e11111111111111111111111", "the upgradeable loader"),
    ("ComputeBudget111111111111111111111111111111", "the Compute Budget program"),
    ("AddressLookupTab1e1111111111111111111111111", "the Address Lookup Table program"),
];

const CALLS_ONLY: &str = "The intent's top-level instructions call only";

pub const REMOTE_BUILD: &str =
    "A remote service built this transaction, and nothing checks the accounts of kinds that the registry does not know";

/// What a recipe that an endpoint builds leaves unchecked. Every other recipe adds nothing.
fn remote_build(recipe: RecipeKind) -> Option<&'static str> {
    match recipe {
        RecipeKind::Remote | RecipeKind::RemoteTransaction => Some(REMOTE_BUILD),
        RecipeKind::Static
        | RecipeKind::Program
        | RecipeKind::Shielded
        | RecipeKind::Read
        | RecipeKind::RemoteOutputs => None,
    }
}

impl<C: Chain> Values<'_, '_, C> {
    /// The sentence of each postcondition, the interface's first, in the order that verification
    /// checks them. A remote build then adds [`REMOTE_BUILD`], so the index of each postcondition's
    /// sentence stays its index.
    pub fn guarantees(&self) -> Result<Vec<String>, RenderError> {
        let stated = self.stated()?;
        let build = remote_build(self.recipe.implementation().recipe()?).map(ToString::to_string);

        stated.iter().map(|condition| self.guarantee(condition, &stated)).chain(build.map(Ok)).collect()
    }

    fn stated(&self) -> Result<Vec<&PostConditionV1>, RenderError> {
        let interface = self.recipe.interface().post_conditions()?;
        let implementation = self.recipe.implementation().implementation_post_conditions()?;

        Ok(interface.iter().chain(implementation).collect())
    }

    fn guarantee(&self, condition: &PostConditionV1, all: &[&PostConditionV1]) -> Result<String, RenderError> {
        let address = |value| self.address(value);
        let name = |value| address(value).map(|address| self.name(&address));
        let mint_name = |value| address(value).map(|mint| self.mint_name(&mint));

        Ok(match condition.decode()? {
            Check::Outflow { from, mint, max } => self.outflow(address(from)?, address(mint)?, max)?,
            Check::Inflow { to, mint, min } => {
                let (to, mint) = (address(to)?, address(mint)?);
                let rent = self.rent_clause(&to, &mint, ", less account rent");
                let min = self.bound_amount(min, &mint)?;

                format!("At least {min} arrives in {}{rent}", self.name(&to))
            }
            Check::NoOtherOutflows { from } => self.no_other_outflows(&address(from)?, all)?,
            Check::InvokesOnly { programs } => self.invokes_only(programs)?,
            Check::Delegates { from, mint, to, max } => format!(
                "{} may take at most {} from each {} account that this intent writes",
                name(to)?,
                self.bound_amount(max, &address(mint)?)?,
                name(from)?
            ),
            Check::NoDelegate { from, mint } => {
                format!(
                    "No delegate may take {} from {} accounts that this intent writes",
                    mint_name(mint)?,
                    name(from)?
                )
            }
            Check::Closes { from, mint } => {
                let from = name(from)?;

                format!(
                    "{from} accounts of {} that this intent writes close, and their rent returns to {from}",
                    mint_name(mint)?
                )
            }
        })
    }

    /// "Other" when an outflow above zero or a close of the same sender moves something. The guards
    /// count the SOL of each account that the sender can withdraw or close as the sender's. The
    /// sender's token accounts keep their authorities by rule 3 (`DESIGN.md`, 4.5) only when it signs.
    fn no_other_outflows(&self, from: &Address, all: &[&PostConditionV1]) -> Result<String, RenderError> {
        let moves = all.iter().try_fold(false, |moves, condition| {
            let check = condition.decode()?;
            let sender = check.outflow().map(|outflow| outflow.owner).or(check.closes().map(|closed| closed.owner));

            match sender {
                Some(sender) if !moves && self.address(sender)? == *from => {
                    let moves_none = check.outflow().map(|outflow| self.is_zero(outflow.amount)).transpose()?;

                    Ok::<_, RenderError>(moves_none != Some(true))
                }
                Some(_) | None => Ok(moves),
            }
        })?;
        let other = if moves { "other " } else { "" };
        let rent = match from == self.recipe.payers().rent {
            true => ", except account rent",
            false => "",
        };
        let signs = self.recipe.present_signer_inputs()?.any(|signer| signer.as_ref() == Ok(from));
        let authorities = match signs {
            true => format!(", and {}", self.token_authorities(from, all)?),
            false => String::new(),
        };

        let known = match self.built_remotely()? {
            true => " of a known kind",
            false => "",
        };

        Ok(format!(
            "No {other}SOL or token leaves {}, nor SOL from an account{known} that it can withdraw or close{rent}{authorities}",
            self.name(from)
        ))
    }

    /// Whether an endpoint built the span, whose guards do not check an account of an unknown kind.
    fn built_remotely(&self) -> Result<bool, RenderError> {
        Ok(remote_build(self.recipe.implementation().recipe()?).is_some())
    }

    /// A `delegates` or `noDelegate` of the owner sets the delegate, so the sentence leaves it out.
    fn token_authorities(&self, owner: &Address, all: &[&PostConditionV1]) -> Result<&'static str, RenderError> {
        let delegated = all.iter().try_fold(false, |delegated, condition| {
            let owns = match condition.decode()?.delegate_rule() {
                Some(rule) if !delegated => self.address(rule.holding.owner)? == *owner,
                Some(_) | None => false,
            };

            Ok::<_, RenderError>(delegated || owns)
        })?;

        Ok(match delegated {
            true => "its token accounts keep their owner and close authority",
            false => {
                "its token accounts keep their owner and close authority without granting any new or larger delegation"
            }
        })
    }

    /// The rent payer may also spend the rent cap, which the guards allow on its SOL.
    fn rent_clause(&self, account: &Address, mint: &Address, clause: &'static str) -> &'static str {
        match *mint == NATIVE_MINT && account == self.recipe.payers().rent {
            true => clause,
            false => "",
        }
    }

    /// An outflow bounded at zero says that none of the mint leaves.
    fn outflow(&self, from: Address, mint: Address, max: ValueRef) -> Result<String, RenderError> {
        if self.is_zero(max)? {
            let rent = self.rent_clause(&from, &mint, ", except account rent");

            return Ok(format!("No {} leaves {}{rent}", self.mint_name(&mint), self.name(&from)));
        }

        let rent = self.rent_clause(&from, &mint, ", plus account rent");

        Ok(format!("At most {} leaves {}{rent}", self.bound_amount(max, &mint)?, self.name(&from)))
    }

    /// The intent states zero for a chained input, and the amount that it reads is never zero.
    fn is_zero(&self, bound: ValueRef) -> Result<bool, RenderError> {
        Ok(self.chained_bound(bound).is_none() && self.bound(bound)? == 0)
    }

    /// The bound of a condition. A chained input has no amount yet, so the bound names the output that
    /// the input reads.
    fn bound_amount(&self, bound: ValueRef, mint: &Address) -> Result<String, RenderError> {
        match self.chained_bound(bound) {
            Some(chained) => Ok(format!("the {} of {}", self.mint_name(mint), chained.amount()?)),
            None => self.amount(self.bound(bound)?, mint),
        }
    }

    /// The chained input that `bound` reads, whose stated amount is zero.
    pub fn chained_bound(&self, bound: ValueRef) -> Option<&ChainedText<'_>> {
        match bound {
            ValueRef::Input(input) => self.chained_input(input),
            ValueRef::None(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::NestedCall(_) => None,
        }
    }

    /// An amount with the decimals of its mint, then the mint. Without decimals it states base units.
    fn amount(&self, integer: u128, mint: &Address) -> Result<String, RenderError> {
        let digits = integer.to_string();
        let decimals = match *mint == NATIVE_MINT {
            true => Some(NATIVE_MINT_DECIMALS),
            false => self.decimals(mint).ok(),
        };

        Ok(match decimals {
            Some(decimals) => format!("{} {}", with_decimals(digits, Some(decimals)), self.mint_name(mint)),
            None => format!("{digits} base units of {}", self.mint_name(mint)),
        })
    }

    pub(crate) fn mint_name(&self, mint: &Address) -> String {
        match *mint == NATIVE_MINT {
            true => "SOL".to_string(),
            false => self.name(mint),
        }
    }

    fn name(&self, address: &Address) -> String {
        self.named(address, crate::Column::Display).unwrap_or_else(|| base58(address))
    }

    /// Other programs, such as the registry, also run at the top level of the transaction, so the
    /// sentence names the intent's instructions.
    fn invokes_only(&self, programs: Range<ImplementationAddresses>) -> Result<String, RenderError> {
        let addresses = self.recipe.implementation().implementation_addresses()?;
        let start = usize::from(programs.first());
        let end = start.saturating_add(usize::from(programs.count()));
        let programs = addresses.get(start..end).ok_or(SpecError::BadIndex)?;
        let names: Vec<String> = programs.iter().map(|program| self.program_name(program)).collect();

        Ok(match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{CALLS_ONLY} {} and {last}", rest.join(", ")),
            Some((last, _)) => format!("{CALLS_ONLY} {last}"),
            None => "The intent's top-level instructions call no program".to_string(),
        })
    }

    fn program_name(&self, program: &Address) -> String {
        let text = base58(program);
        let known = PROGRAM_NAMES.iter().find(|(address, _)| *address == text).map(|(_, name)| *name);

        match known {
            Some(name) => name.to_string(),
            None if *program == REGISTRY_PROGRAM => "the intents registry".to_string(),
            None => self.name(program),
        }
    }
}
