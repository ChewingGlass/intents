//! The buffer: the PDA that holds the program's float of each asset and share mint, and that runs
//! every inner intent. A call may move the float only within the call. A user's spend draws from
//! the float, and the inner intent refills it, so a user takes out only what the vault pays in.
//!
//! [`OpenFloat::close`] walks every account of the call after it runs. So a buffer token account
//! that the call creates starts with zero tokens. The buffer and its existing token accounts
//! retain their lamports. Existing token accounts retain their program, identity and extensions.

use alloc::vec::Vec;
use core::ops::Range;

use anchor_lang::prelude::*;
#[cfg(feature = "test-private")]
use sdp_intents_bunker_text::FLOAT_RETAINED_DECIMAL_PLACES;
use sdp_intents_engine::token::{
    TokenAccount, TokenIdentity, ACCOUNT_TYPE_ACCOUNT, CLOSE_AUTHORITY, DELEGATE, TOKEN_ACCOUNT_LEN,
};
#[cfg(feature = "test-private")]
use sdp_intents_spec::mint::{mint_decimals, MintAccount};
use sdp_intents_spec::Address as SpecAddress;

use crate::error::PrivateEarnError;

pub const BUFFER_SEED: &[u8] = b"buffer";

/// The delegate, the state, the native reserve, the delegated amount, and the close authority.
const AFTER_AMOUNT: Range<usize> = 72..165;
const AFTER_AMOUNT_LEN: usize = 93;
const STATE: usize = 108;
const STATE_INITIALIZED: u8 = 1;
const IMMUTABLE_OWNER_EXTENSION: [u8; 4] = [7, 0, 0, 0];
/// The tag of a `COption` that holds nothing.
const NONE_TAG: [u8; 4] = [0; 4];
/// How much each balance of the buffer may gain in a call. None may lose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloatBound {
    NoDecrease,
    /// At most one grid step: 0.01 of its token. A spend fixes its amounts in its proof, and a
    /// vault pays a little more by the time that the call lands, so the owner's note takes the
    /// amount rounded down. The step also limits what a page that sets a smaller note keeps.
    #[cfg(feature = "test-private")]
    AtMostOneGridStep,
}

/// The buffer's balances before a call.
#[must_use = "a float that opens must close after the call"]
pub(crate) struct OpenFloat {
    lamports: u64,
    token_accounts: Vec<ProtectedTokenAccount>,
}

struct ProtectedTokenAccount {
    address: Address,
    identity: TokenIdentity,
    lamports: u64,
    amount: u64,
    after_amount: [u8; AFTER_AMOUNT_LEN],
    extensions: TokenExtensions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenExtensions {
    None,
    ImmutableOwner,
    Preserve([u8; 32]),
}

impl TokenExtensions {
    fn read(data: &[u8]) -> Self {
        match data.get(TOKEN_ACCOUNT_LEN..) {
            None | Some([] | [ACCOUNT_TYPE_ACCOUNT]) => Self::None,
            Some([ACCOUNT_TYPE_ACCOUNT, tlv @ ..]) if tlv == IMMUTABLE_OWNER_EXTENSION => Self::ImmutableOwner,
            Some(bytes) => Self::Preserve(anchor_lang::sha256(bytes)),
        }
    }
}

impl OpenFloat {
    /// Reads the buffer's lamports and each of its token accounts among `accounts`.
    pub(crate) fn open(buffer: &AccountView, accounts: &[AccountView]) -> Result<Self> {
        let token_accounts = unique(accounts)
            .filter_map(|view| ProtectedTokenAccount::read(view, buffer.address()).transpose())
            .collect::<Result<Vec<_>>>()?;

        Ok(Self { lamports: buffer.lamports(), token_accounts })
    }

    /// Fails unless each balance of the buffer among `accounts` ends within `bound` of where it
    /// started. A token account that the call creates starts at zero, with no delegate and no
    /// close authority.
    pub(crate) fn close(self, buffer: &AccountView, accounts: &[AccountView], bound: FloatBound) -> Result<()> {
        check_gain(self.lamports, buffer.lamports(), bound.lamports_step()?)?;

        let all_read_again =
            self.token_accounts.iter().all(|before| accounts.iter().any(|view| *view.address() == before.address));
        require!(all_read_again, PrivateEarnError::WrongAccount);

        let mut gains = FloatGains::new(bound);
        for view in unique(accounts) {
            let before = self.token_accounts.iter().find(|before| before.address == *view.address());
            let after = ProtectedTokenAccount::read(view, buffer.address())?;

            match (before, after) {
                (Some(_), None) => return Err(PrivateEarnError::AccountLeftBuffer.into()),
                (None, None) => {}
                (Some(before), Some(after)) => {
                    before.check_identity(&after)?;
                    check_gain(before.lamports, after.lamports, None)?;
                    gains.add(before.amount, &after, accounts)?;
                }
                (None, Some(after)) => {
                    require!(after.is_plain(), PrivateEarnError::FloatAuthorityChanged);
                    gains.add(0, &after, accounts)?;
                }
            }
        }

        Ok(())
    }
}

struct FloatGains {
    #[cfg(feature = "test-private")]
    bound: FloatBound,
    #[cfg(feature = "test-private")]
    mints: Vec<MintGain>,
}

#[cfg(feature = "test-private")]
struct MintGain {
    mint: SpecAddress,
    amount: u128,
    cap: u128,
}

impl FloatGains {
    fn new(_bound: FloatBound) -> Self {
        Self {
            #[cfg(feature = "test-private")]
            bound: _bound,
            #[cfg(feature = "test-private")]
            mints: Vec::new(),
        }
    }

    fn add(&mut self, before: u64, after: &ProtectedTokenAccount, _accounts: &[AccountView]) -> Result<()> {
        let _gain = after.amount.checked_sub(before).ok_or(PrivateEarnError::FloatDecreased)?;

        #[cfg(feature = "test-private")]
        if self.bound == FloatBound::AtMostOneGridStep && _gain != 0 {
            self.add_mint(after, _gain, _accounts)?;
        }

        Ok(())
    }

    #[cfg(feature = "test-private")]
    fn add_mint(&mut self, account: &ProtectedTokenAccount, gain: u64, accounts: &[AccountView]) -> Result<()> {
        if let Some(total) = self.mints.iter_mut().find(|total| total.mint == account.identity.mint) {
            total.amount = total.amount.checked_add(u128::from(gain)).ok_or(PrivateEarnError::FloatChanged)?;
            require!(total.amount <= total.cap, PrivateEarnError::FloatChanged);
        } else {
            let cap = token_cap(account, accounts)?;
            let amount = u128::from(gain);
            require!(amount <= cap, PrivateEarnError::FloatChanged);
            self.mints.push(MintGain { mint: account.identity.mint, amount, cap });
        }

        Ok(())
    }
}

impl FloatBound {
    fn lamports_step(self) -> Result<Option<u64>> {
        match self {
            FloatBound::NoDecrease => Ok(None),
            #[cfg(feature = "test-private")]
            FloatBound::AtMostOneGridStep => {
                let cap = u64::try_from(retained_base_units(9)).map_err(|_| PrivateEarnError::BadData)?;

                Ok(Some(cap))
            }
        }
    }
}

fn check_gain(before: u64, after: u64, step: Option<u64>) -> Result<()> {
    let gained = after.checked_sub(before).ok_or(PrivateEarnError::FloatDecreased)?;
    require!(step.is_none_or(|step| gained <= step), PrivateEarnError::FloatChanged);

    Ok(())
}

/// Each account of `accounts` once, at its first place.
fn unique(accounts: &[AccountView]) -> impl Iterator<Item = &AccountView> {
    accounts
        .iter()
        .enumerate()
        .filter(|(at, view)| !accounts.iter().take(*at).any(|earlier| earlier.address() == view.address()))
        .map(|(_, view)| view)
}

impl ProtectedTokenAccount {
    /// The token account's fields, or `None` when the account is not a Token or Token-2022 account
    /// that `buffer` owns.
    fn read(view: &AccountView, buffer: &Address) -> Result<Option<Self>> {
        let data = view.try_borrow()?;
        let program = SpecAddress(*view.owner().as_array());

        let Some(token) = TokenAccount::parse(&program, &data) else { return Ok(None) };
        let identity = token.identity().ok_or(PrivateEarnError::BadData)?;

        if identity.authority.0 != *buffer.as_array() {
            return Ok(None);
        }

        let after_amount = data.get(AFTER_AMOUNT).ok_or(PrivateEarnError::BadData)?;

        Ok(Some(Self {
            address: *view.address(),
            identity,
            lamports: view.lamports(),
            amount: token.balance().ok_or(PrivateEarnError::BadData)?,
            after_amount: after_amount.try_into().map_err(|_| PrivateEarnError::BadData)?,
            extensions: TokenExtensions::read(&data),
        }))
    }

    fn check_identity(&self, other: &Self) -> Result<()> {
        require!(
            self.identity == other.identity
                && self.after_amount == other.after_amount
                && self.extensions == other.extensions,
            PrivateEarnError::FloatAuthorityChanged
        );

        Ok(())
    }

    /// Initialized, with no delegate and no close authority, as a new token account is.
    fn is_plain(&self) -> bool {
        let field = |at: usize| self.after_amount.get(at.saturating_sub(AFTER_AMOUNT.start)..);
        let holds_none =
            |range: Range<usize>| field(range.start).and_then(|bytes| bytes.first_chunk::<4>()) == Some(&NONE_TAG);

        holds_none(DELEGATE)
            && holds_none(CLOSE_AUTHORITY)
            && field(STATE).and_then(|bytes| bytes.first()) == Some(&STATE_INITIALIZED)
            && matches!(self.extensions, TokenExtensions::None | TokenExtensions::ImmutableOwner)
    }
}

#[cfg(feature = "test-private")]
fn token_cap(token_account: &ProtectedTokenAccount, accounts: &[AccountView]) -> Result<u128> {
    let mint = accounts
        .iter()
        .find(|view| *view.address().as_array() == token_account.identity.mint.0)
        .ok_or(PrivateEarnError::WrongAccount)?;

    require!(*mint.owner().as_array() == token_account.identity.program.address().0, PrivateEarnError::WrongAccount);
    let decimals = decimals(mint).ok_or(PrivateEarnError::WrongAccount)?;

    Ok(retained_base_units(decimals))
}

#[cfg(feature = "test-private")]
fn retained_base_units(decimals: u8) -> u128 {
    decimals.checked_sub(FLOAT_RETAINED_DECIMAL_PLACES).map_or(0, |exponent| 10u128.saturating_pow(u32::from(exponent)))
}

/// The decimals of `mint`, or `None` when it is not a mint of either token program.
#[cfg(feature = "test-private")]
pub(crate) fn decimals(mint: &AccountView) -> Option<u8> {
    let data = mint.try_borrow().ok()?;
    let owner = SpecAddress(*mint.owner().as_array());

    mint_decimals(&SpecAddress(*mint.address().as_array()), Some(MintAccount { owner: &owner, data: &data }))
}

#[cfg(test)]
mod tests {
    use anchor_lang::testing::AccountBuffer;
    use sdp_intents_spec::token::{AMOUNT, MINT, OWNER, TOKEN_2022_PROGRAM, TOKEN_PROGRAM};

    use super::*;

    const BUFFER: [u8; 32] = [1; 32];
    const MINT_ADDRESS: [u8; 32] = [2; 32];
    const TOKEN_ACCOUNT: [u8; 32] = [3; 32];
    const SYSTEM: [u8; 32] = [0; 32];
    /// A mint of 6 decimals, whose grid step is 10,000.
    const DECIMALS: u8 = 6;

    type Buffer = AccountBuffer<512>;

    fn account(address: [u8; 32], owner: [u8; 32], data: &[u8], lamports: u64) -> Buffer {
        let buffer = Buffer::new();
        buffer.init(address, owner, data.len(), false, true, false);
        buffer.write_data(data);
        buffer.set_lamports(lamports);
        buffer
    }

    fn token_data(amount: u64, delegate_tag: u8) -> [u8; 165] {
        let mut data = [0; 165];
        data[MINT].copy_from_slice(&MINT_ADDRESS);
        data[OWNER].copy_from_slice(&BUFFER);
        data[AMOUNT].copy_from_slice(&amount.to_le_bytes());
        data[DELEGATE.start] = delegate_tag;
        data[STATE] = STATE_INITIALIZED;
        data
    }

    fn mint_data() -> [u8; 82] {
        let mut data = [0; 82];
        data[44] = DECIMALS;
        data[45] = 1;
        data
    }

    /// The buffer, its mint, and the account at `TOKEN_ACCOUNT`, as views over the buffers.
    struct Call {
        buffer: Buffer,
        mint: Buffer,
        token_account: Buffer,
    }

    impl Call {
        fn new(token_account: Buffer) -> Self {
            Self {
                buffer: account(BUFFER, SYSTEM, &[], 1_000_000_000),
                mint: account(MINT_ADDRESS, TOKEN_PROGRAM.0, &mint_data(), 1_000_000),
                token_account,
            }
        }

        #[allow(unsafe_code, reason = "only an unsafe constructor builds a view over a test buffer")]
        fn views(&self) -> (AccountView, [AccountView; 2]) {
            // SAFETY: each buffer is initialized and outlives the views, which the test drops
            // first.
            unsafe { (self.buffer.view(), [self.mint.view(), self.token_account.view()]) }
        }

        fn run(&self, during: impl FnOnce(&Self), bound: FloatBound) -> Result<()> {
            let (buffer, accounts) = self.views();
            let float = OpenFloat::open(&buffer, &accounts)?;
            during(self);

            float.close(&buffer, &accounts, bound)
        }
    }

    fn is(result: Result<()>, error: PrivateEarnError) -> bool {
        result.err() == Some(error.into())
    }

    fn missing_account() -> Buffer {
        account(TOKEN_ACCOUNT, SYSTEM, &[], 0)
    }

    fn token_account(amount: u64) -> Buffer {
        account(TOKEN_ACCOUNT, TOKEN_PROGRAM.0, &token_data(amount, 0), 2_039_280)
    }

    fn becomes_token_account(call: &Call, amount: u64) {
        call.token_account.set_owner(TOKEN_PROGRAM.0);
        call.token_account.set_data_len(165);
        call.token_account.write_data(&token_data(amount, 0));
    }

    /// A spend withdraws to the buffer, and the inner intent deposits it into a vault whose share
    /// account the call creates. The shares count from zero, so the call fails.
    #[cfg(feature = "test-private")]
    #[test]
    fn a_token_account_that_the_call_creates_counts_from_zero() {
        let call = Call::new(missing_account());

        let created = call.run(|call| becomes_token_account(call, 100_000_000), FloatBound::AtMostOneGridStep);
        assert!(is(created, PrivateEarnError::FloatChanged));
    }

    #[cfg(feature = "test-private")]
    #[test]
    fn a_gain_of_one_grid_step_passes() {
        let call = Call::new(token_account(5));

        let gained =
            call.run(|call| call.token_account.write_data(&token_data(10_005, 0)), FloatBound::AtMostOneGridStep);
        assert!(gained.is_ok(), "{gained:?}");
    }

    #[cfg(feature = "test-private")]
    #[test]
    fn the_cap_floors_fractional_base_units() {
        assert_eq!([0, 1, 2, 6].map(retained_base_units), [0, 0, 1, 10_000]);
    }

    #[cfg(feature = "test-private")]
    #[test]
    fn two_accounts_share_one_mint_allowance() {
        let call = Call::new(token_account(5));
        let other = account([4; 32], TOKEN_PROGRAM.0, &token_data(5, 0), 2_039_280);
        let (buffer, [mint, token]) = call.views();
        #[allow(unsafe_code, reason = "the test uses a view of an initialized buffer")]
        // SAFETY: The buffer outlives the view.
        let other_view = unsafe { other.view() };
        let accounts = [mint, token, other_view];
        let float = OpenFloat::open(&buffer, &accounts).unwrap();

        call.token_account.write_data(&token_data(6_005, 0));
        other.write_data(&token_data(6_005, 0));

        assert!(is(float.close(&buffer, &accounts, FloatBound::AtMostOneGridStep), PrivateEarnError::FloatChanged));
    }

    #[test]
    fn a_new_token_account_may_gain_in_a_public_call() {
        let call = Call::new(missing_account());

        let created = call.run(|call| becomes_token_account(call, 100_000_000), FloatBound::NoDecrease);
        assert!(created.is_ok(), "{created:?}");
    }

    /// An empty token account that the buffer signs to close sends its rent elsewhere.
    #[test]
    fn a_token_account_that_leaves_the_buffer_fails() {
        let call = Call::new(token_account(0));

        let closed = call.run(
            |call| {
                call.token_account.set_owner(SYSTEM);
                call.token_account.set_data_len(0);
            },
            FloatBound::NoDecrease,
        );
        assert!(is(closed, PrivateEarnError::AccountLeftBuffer));
    }

    /// A delegate could take the float after the call, outside any check.
    #[test]
    fn a_new_delegate_fails() {
        let call = Call::new(token_account(7));

        let delegated = call.run(|call| call.token_account.write_data(&token_data(7, 1)), FloatBound::NoDecrease);
        assert!(is(delegated, PrivateEarnError::FloatAuthorityChanged));
    }

    #[test]
    fn a_created_token_account_with_a_delegate_fails() {
        let call = Call::new(missing_account());

        let created = call.run(
            |call| {
                becomes_token_account(call, 0);
                call.token_account.write_data(&token_data(0, 1));
            },
            FloatBound::NoDecrease,
        );
        assert!(is(created, PrivateEarnError::FloatAuthorityChanged));
    }

    /// The buffer signs a SOL deposit or a system transfer wherever a call names it, so its own
    /// lamports are a balance of the float.
    #[test]
    fn the_buffers_lamports_may_not_decrease() {
        let call = Call::new(token_account(7));

        let spent = call.run(|call| call.buffer.set_lamports(500_000_000), FloatBound::NoDecrease);
        assert!(is(spent, PrivateEarnError::FloatDecreased));
    }

    #[test]
    fn a_token_account_may_not_decrease() {
        let call = Call::new(token_account(7));

        let spent = call.run(|call| call.token_account.write_data(&token_data(6, 0)), FloatBound::NoDecrease);
        assert!(is(spent, PrivateEarnError::FloatDecreased));
    }

    #[test]
    fn a_token_account_retains_its_lamports() {
        let call = Call::new(account(TOKEN_ACCOUNT, TOKEN_2022_PROGRAM.0, &token_data(7, 0), 3_000_000));

        let decreased = call.run(|call| call.token_account.set_lamports(2_500_000), FloatBound::NoDecrease);

        assert!(is(decreased, PrivateEarnError::FloatDecreased));
    }

    #[test]
    fn a_token_account_retains_its_token_program() {
        let call = Call::new(token_account(7));

        let changed = call.run(|call| call.token_account.set_owner(TOKEN_2022_PROGRAM.0), FloatBound::NoDecrease);

        assert!(is(changed, PrivateEarnError::FloatAuthorityChanged));
    }

    #[test]
    fn extension_policy_preserves_existing_bytes_and_limits_new_accounts() {
        let with_extension = |tlv: &[u8]| [token_data(7, 0).as_slice(), &[ACCOUNT_TYPE_ACCOUNT], tlv].concat();
        let immutable = with_extension(&[7, 0, 0, 0]);
        let other = with_extension(&[8, 0, 1, 0, 0]);
        let call = Call::new(account(TOKEN_ACCOUNT, TOKEN_2022_PROGRAM.0, &other, 3_000_000));
        let changed =
            call.run(|call| call.token_account.write_data(&with_extension(&[8, 0, 1, 0, 1])), FloatBound::NoDecrease);
        assert!(is(changed, PrivateEarnError::FloatAuthorityChanged));

        let initialize = |data: &[u8]| {
            Call::new(missing_account()).run(
                |call| {
                    call.token_account.set_owner(TOKEN_2022_PROGRAM.0);
                    call.token_account.set_data_len(u64::try_from(data.len()).unwrap());
                    call.token_account.write_data(data);
                },
                FloatBound::NoDecrease,
            )
        };
        assert!(initialize(&immutable).is_ok());
        assert!(is(initialize(&other), PrivateEarnError::FloatAuthorityChanged));
    }
}
