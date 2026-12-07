//! The sentence of each postcondition. The spec words each kind from its arguments, so no document
//! can state more than its check covers (`DESIGN.md`, 4.1, "Guarantees").
//!
//! Each sentence states only what the registry's guards check (`sdp-intents-guards`). A bound holds on the
//! accounts that the intent's instructions can change, so a sentence about the state of accounts,
//! such as a delegate, names the accounts that the intent writes. The guards of a remote build do not
//! check an account of a kind that they do not know, so a sentence that counts accounts by kind names
//! the known kinds, and the list ends with [`REMOTE_BUILD`].

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use sdp_intents_engine::Chain;
use sdp_intents_spec::mint::{NATIVE_MINT, NATIVE_MINT_DECIMALS};
use sdp_intents_spec::wire::PostConditionV1;
use sdp_intents_spec::{Address, CheckKind, RecipeKind, SpecError, ValueRef, REGISTRY_PROGRAM};

use crate::template::{base58, with_decimals};
use crate::values::{Table, Values};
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

/// A postcondition and the document whose tables its values index.
#[derive(Clone, Copy)]
struct Stated<'d> {
    check: &'d PostConditionV1,
    table: Table,
}

/// What a recipe that an endpoint builds leaves unchecked. Every other recipe adds nothing.
fn remote_build(recipe: RecipeKind) -> Option<&'static str> {
    match recipe {
        RecipeKind::Remote | RecipeKind::RemoteTransaction => Some(REMOTE_BUILD),
        RecipeKind::Static
        | RecipeKind::Program
        | RecipeKind::Shielded
        | RecipeKind::Flow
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

        stated.iter().map(|condition| self.guarantee(*condition, &stated)).chain(build.map(Ok)).collect()
    }

    fn stated(&self) -> Result<Vec<Stated<'_>>, RenderError> {
        let interface = self.recipe.interface().post_conditions()?;
        let implementation = self.recipe.implementation().post_conditions()?;
        let of = |table| move |check| Stated { check, table };

        Ok(interface
            .iter()
            .map(of(Table::Interface))
            .chain(implementation.iter().map(of(Table::Implementation)))
            .collect())
    }

    fn guarantee(&self, condition: Stated<'_>, all: &[Stated<'_>]) -> Result<String, RenderError> {
        let check = condition.check;
        let [first, second, third] = check.args.map(ValueRef::try_from);
        let address = |value: Result<ValueRef, SpecError>| self.address(value?, condition.table);
        let name = |value| address(value).map(|address| self.name(&address));
        let mint = |value| address(value).map(|mint| self.mint_name(&mint));

        Ok(match CheckKind::try_from(check.check)? {
            CheckKind::Outflow => {
                let (from, mint_address) = (address(first)?, address(second)?);
                let rent = self.rent_clause(&from, &mint_address, ", plus account rent");

                format!("At most {} leaves {}{rent}", self.amount(third?, &mint_address)?, self.name(&from))
            }
            CheckKind::Inflow => {
                let (to, mint_address) = (address(first)?, address(second)?);
                let rent = self.rent_clause(&to, &mint_address, ", less account rent");

                format!("At least {} arrives in {}{rent}", self.amount(third?, &mint_address)?, self.name(&to))
            }
            CheckKind::NoOutflow => {
                let (from, mint_address) = (address(first)?, address(second)?);
                let rent = self.rent_clause(&from, &mint_address, ", except account rent");

                format!("No {} leaves {}{rent}", self.mint_name(&mint_address), self.name(&from))
            }
            CheckKind::NoOtherOutflows => self.no_other_outflows(&address(first)?, all)?,
            CheckKind::NoAuthorityChange => {
                let account = address(first)?;
                let sets = all.iter().any(|condition| condition.check.check == u8::from(CheckKind::SetsAuthority));
                let (known, passed) = match (self.built_remotely()?, sets) {
                    (false, false) => ("", ""),
                    (false, true) => ("", " that this intent does not pass on"),
                    (true, false) => (" that the registry knows", ""),
                    (true, true) => (" that the registry knows", " and that this intent does not pass on"),
                };

                format!(
                    "{} keeps its {} authorities{known}{passed}, and {}",
                    self.name(&account),
                    self.authority_kinds()?,
                    self.token_authorities(&account, all)?
                )
            }
            CheckKind::SetsAuthority => {
                let declared = self.declared_kind_names()?;
                let kinds = match declared.is_empty() {
                    true => "declared".to_string(),
                    false => declared.join(" or "),
                };

                format!("Each {kinds} authority of {} that a signer holds passes to {}", name(first)?, name(second)?)
            }
            CheckKind::InvokesOnly => self.invokes_only(check)?,
            CheckKind::Delegates => {
                let delegate = self.address(ValueRef::try_from(check.delegate())?, condition.table)?;
                let mint_address = address(second)?;

                format!(
                    "{} may take at most {} from each {} account that this intent writes",
                    self.name(&delegate),
                    self.amount(third?, &mint_address)?,
                    name(first)?
                )
            }
            CheckKind::NoDelegate => {
                format!("No delegate may take {} from {} accounts that this intent writes", mint(second)?, name(first)?)
            }
            CheckKind::Closes => {
                let from = name(first)?;

                format!(
                    "{from} accounts of {} that this intent writes close, and their rent returns to {from}",
                    mint(second)?
                )
            }
        })
    }

    /// "Other" when an outflow or a close of the same sender moves something. The guards count the
    /// SOL of each account that the sender can withdraw or close as the sender's. The sender's token
    /// accounts keep their authorities by rule 3 (`DESIGN.md`, 4.5) only when it signs.
    fn no_other_outflows(&self, from: &Address, all: &[Stated<'_>]) -> Result<String, RenderError> {
        let moves = all.iter().try_fold(false, |moves, condition| {
            let kind = CheckKind::try_from(condition.check.check)?;
            let sender = || self.address(ValueRef::try_from(condition.check.args[0])?, condition.table);

            Ok::<_, RenderError>(
                moves || (matches!(kind, CheckKind::Outflow | CheckKind::Closes) && sender()? == *from),
            )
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

    /// The native kinds whose authorities rule 3 keeps, then the kinds that the implementation
    /// declares, such as `mint, stake, nonce, upgrade, lookup table, vote and Kamino obligation`.
    fn authority_kinds(&self) -> Result<String, RenderError> {
        let native = ["mint", "stake", "nonce", "upgrade", "lookup table", "vote"].map(String::from);
        let kinds: Vec<String> = native.into_iter().chain(self.declared_kind_names()?).collect();

        Ok(match kinds.split_last() {
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        })
    }

    fn declared_kind_names(&self) -> Result<Vec<String>, RenderError> {
        self.recipe
            .implementation()
            .account_kinds()?
            .iter()
            .map(|kind| {
                let name = self.recipe.implementation().text(kind.name)?;

                Ok(String::from_utf8_lossy(name).into_owned())
            })
            .collect()
    }

    /// A `delegates` or `noDelegate` of the owner sets the delegate, so the sentence leaves it out.
    fn token_authorities(&self, owner: &Address, all: &[Stated<'_>]) -> Result<&'static str, RenderError> {
        let delegated = all.iter().try_fold(false, |delegated, condition| {
            let kind = CheckKind::try_from(condition.check.check)?;
            let sender = || self.address(ValueRef::try_from(condition.check.args[0])?, condition.table);

            Ok::<_, RenderError>(
                delegated || (matches!(kind, CheckKind::Delegates | CheckKind::NoDelegate) && sender()? == *owner),
            )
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

    /// An amount with the decimals of its mint, then the mint. Without decimals it states base units.
    fn amount(&self, value: ValueRef, mint: &Address) -> Result<String, RenderError> {
        let digits = self.integer(value)?.to_string();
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
        let key = base58(address);

        match self.label(address, crate::Column::Display) {
            Some(label) => format!("{key} ({label:?})"),
            None => key,
        }
    }

    /// Other programs, such as the registry, also run at the top level of the transaction, so the
    /// sentence names the intent's instructions.
    fn invokes_only(&self, check: &PostConditionV1) -> Result<String, RenderError> {
        let addresses = self.recipe.implementation().addresses()?;
        let start = usize::from(check.programs.first);
        let end = start.saturating_add(usize::from(check.programs.count));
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
            None if *program == REGISTRY_PROGRAM => "the SDP registry".to_string(),
            None => self.name(program),
        }
    }
}
