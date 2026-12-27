use anchor_lang::prelude::*;

use crate::verify;

/// Holds no account. Every account is a remaining account, readonly, in the caller's order.
#[derive(Accounts)]
pub struct CheckRender {}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct CheckRenderArgs<'a> {
    /// The address whose governing scope rules the bundle.
    pub principal: Address,
    pub form: BundleForm,
    pub checks: TextChecks,
    /// `IndexedInstructions` over the remaining accounts: the span's calls with their CPI roles.
    pub calls: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum BundleForm {
    /// One or more steps.
    Steps,
    /// No step: the call pays only the relay fee.
    FeeOnly,
}

/// Which checks the text pass runs. Under `WithItsExecute` the caller runs the registry's `execute` of
/// exactly this call later in the same transaction. The text then prints each passed account, and
/// skips the checks that `execute` repeats: the derivation of each account and the build of each
/// step. Such a text is only trustworthy when that `execute` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum TextChecks {
    /// Every check, so the text alone shows that `execute` can run the call.
    Everything,
    /// Fewer checks. The text is weaker: the caller must prove that the registry's `execute` of this
    /// call runs later in the transaction.
    WithItsExecute,
}

pub fn check_render_v1(ctx: &mut Context<CheckRender>, args: CheckRenderArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::check_render(passed, &args)
}

#[cfg(test)]
mod tests {
    use anchor_lang::{wincode, InstructionData, TryAccounts, BORSH_CONFIG};
    use intents_spec::registry::checks::{self, check_direct_data, check_render_data};
    use intents_spec::Address as SpecAddress;

    use super::*;
    use crate::instructions::{CheckDirect, CheckDirectArgs, DirectArgs, StepCore};
    use crate::intent_args::AccountCount;

    /// Neither check names an account, so a verifier passes every account readonly.
    #[test]
    fn the_check_accounts_hold_no_writable_account() {
        assert_eq!(<CheckRender as TryAccounts>::HEADER_SIZE, 0);
        assert_eq!(<CheckDirect as TryAccounts>::HEADER_SIZE, 0);
    }

    #[test]
    fn the_check_writers_match_anchor() {
        let principal = Address::new_from_array([1; 32]);
        let render = |written| check_render_data(&SpecAddress([1; 32]), checks::BundleForm::FeeOnly, written, &[2]);
        for (value, written) in [
            (TextChecks::Everything, checks::TextChecks::Everything),
            (TextChecks::WithItsExecute, checks::TextChecks::WithItsExecute),
        ] {
            let args = CheckRenderArgs { principal, form: BundleForm::FeeOnly, checks: value, calls: &[2] };
            assert_eq!(crate::instruction::CheckRenderV1 { args }.data(), render(written).unwrap());
        }

        let step = StepCore {
            intent: b"intent",
            outputs: &[],
            builder_stated: &[5, 6],
            accounts: &[0, 1, 2, 3],
            chain_len: AccountCount::new(0),
            nested_calls: &[],
            builder_program_data: AccountCount::new(0),
        };
        let direct = DirectArgs { step, expires_at: 7, issued_at: 8, relay_fee: Some(9), labels: None };
        let direct_bytes = wincode::config::serialize(&direct, BORSH_CONFIG).unwrap();
        let data = check_direct_data(&SpecAddress([1; 32]), &SpecAddress([4; 32]), &[2], &direct_bytes).unwrap();
        let authority = Address::new_from_array([4; 32]);
        let args = CheckDirectArgs { principal, authority, calls: &[2], direct };

        assert_eq!(crate::instruction::CheckDirectV1 { args }.data(), data);
    }
}
