//! Sketch, not compiled. An open swap order: the owner's tokens wait in an escrow that the order
//! owns, and anyone fills a part of them by paying the owner in the same instruction.
//!
//! The order never signs a filler's instruction, and never acts for the owner after `post`. So
//! the owner's authority is never lent to code that no one checked. A fill measures what reached
//! the owner's receiving account around the filler's transfer alone, inside `fill`, so no other
//! instruction of the transaction can count toward it.
//!
//! Instructions: `post` (the owner signs), `fill` (anyone, or the named filler until its window
//! ends), `cancel` (the owner signs), `close` (anyone, after expiry, after the last fill, or after
//! `invalidate_all`), `invalidate_all` (the owner signs), `build_post_v1` (the builder of
//! `intents.order.post`, readonly).

// ---------------------------------------------------------------------------------------------
// State. Offsets count from byte 0 of the account data, the 8-byte discriminator included, as the
// static read `intents.order.status` reads them. Each offset gets a `const` assertion.
// ---------------------------------------------------------------------------------------------

pub const PROFILE_SEED: &[u8] = b"profile";
pub const ORDER_SEED: &[u8] = b"order";

/// One for each owner. It numbers the orders, so a wallet lists them by number with no
/// `getProgramAccounts`, and `stale` ends every order numbered at or below it.
#[repr(C)]
pub struct ProfileV1 {
    pub version: u8,       // 8
    pub bump: u8,          // 9
    pub reserved0: [u8; 6],
    pub orders: PodU64,    // 16: the last order number used
    pub stale: PodU64,     // 24: every order numbered at or below it is void
    pub reserved: [u8; 32],
}

#[repr(C)]
pub struct OrderV1 {
    pub version: u8,                // 8
    pub bump: u8,                   // 9
    pub flags: u8,                  // 10: bit 0 = a named filler
    pub reserved0: u8,              // 11
    pub order_id: PodU64,           // 12
    pub owner: Address,             // 20
    pub rent_payer: Address,        // 52
    pub reserved1: PodU64,          // 84
    pub sell_mint: Address,         // 92
    pub buy_mint: Address,          // 124
    pub receive: Address,           // 156: the owner's account of `buy_mint`
    pub escrow: Address,            // 188: the order's associated token account of `sell_mint`
    pub amount: PodU64,             // 220: sell, in total
    pub filled: PodU64,             // 228: sell, given to fillers so far
    pub received: PodU64,           // 236: buy, what reached `receive` so far
    pub min_out: PodU64,            // 244: buy for `amount`, the floor
    pub start_min_out: PodU64,      // 252: buy for `amount` at `posted_at`
    pub posted_at: PodU64,          // 260
    pub auction_ends: PodU64,       // 268
    pub expires_at: PodU64,         // 276
    pub min_fill: PodU64,           // 284
    pub filler: Address,            // 292: zero unless bit 0 of `flags`
    pub exclusive_until: PodU64,    // 324
    pub reserved: [u8; 28],         // 332, parsed as zero
}
// const _: () = assert!(core::mem::size_of::<OrderV1>() + 8 == 360);
// const _: () = assert!(core::mem::offset_of!(OrderV1, amount) + 8 == 220);  ... one per field

// ---------------------------------------------------------------------------------------------
// The price. Everything rounds in the owner's favour: a credit to the owner rounds up.
// ---------------------------------------------------------------------------------------------

/// The buy that the whole `amount` must bring at `now`: `start_min_out` at `posted_at`, falling in
/// a line to `min_out` at `auction_ends`, then `min_out`. The line rounds up.
fn min_out_at(order: &OrderV1, now: u64) -> Result<u64> {
    // elapsed = clamp(now - posted_at, 0, auction_ends - posted_at)
    // drop    = (start_min_out - min_out) * elapsed / (auction_ends - posted_at), rounded down
    // return start_min_out - drop
    todo!()
}

/// What a fill of `give` must pay: `give * min_out_at(now) / amount`, rounded up, in u128. A
/// sum of parts rounded up is never below the whole rounded up, so partial fills never pay the
/// owner less than one fill of the same total.
fn required_pay(order: &OrderV1, give: NonZeroU64, now: u64) -> Result<u64> {
    todo!()
}

// ---------------------------------------------------------------------------------------------
// fill
// ---------------------------------------------------------------------------------------------

/// allow-verbose: a design sketch of the ABI that fillers build bytes from.
/// Accounts:
///  0 filler        signer     pays the owner, and is the only signer that the order reads
///  1 order         writable
///  2 profile                  the owner's, for `stale`
///  3 escrow        writable   `order.escrow`
///  4 sell_mint                `order.sell_mint`
///  5 give_to       writable   any account of `sell_mint`: the filler's choice
///  6 pay_from      writable   the filler's account of `buy_mint`
///  7 buy_mint                 `order.buy_mint`
///  8 receive       writable   `order.receive`
///  9 sell_program             the owner of `sell_mint`
/// 10 buy_program              the owner of `buy_mint`
///
/// SOL on either side uses the System program in place of a token account: a SOL escrow is the
/// order's own lamports above its rent, and a SOL receive is the owner's address.
pub struct FillArgs {
    /// Sell that the filler takes.
    pub give: NonZeroU64,
    /// Buy that the filler sends. At least `required_pay`, plus any transfer fee of the mint.
    pub pay: u64,
}

/// allow-verbose: the check order is the design; the sketch has no body yet.
/// Checks, in order. Each refusal names its reason.
///  1. now < expires_at                                   Expired
///  2. order_id > profile.stale                           Invalidated
///  3. now >= exclusive_until, or filler == order.filler  Exclusive
///  4. give <= amount - filled                            Overfill
///  5. give >= min_fill, or give == amount - filled       BelowMinFill
///  6. before = amount of `receive`
///     transfer `pay` from `pay_from` to `receive`, signed by `filler`
///     got = amount of `receive` - before
///     got >= required_pay(give, now)                     Underpaid
///  7. transfer `give` from `escrow` to `give_to`, signed by the order PDA
///  8. filled += give, received += got
///  9. emit Filled { order, filler, give, got, filled, received }
/// The order refuses a mint with a transfer hook at `post`, so no transfer here runs code that a
/// filler or a mint authority chose, other than the token program itself.
pub fn fill(/* ... */) {}

// ---------------------------------------------------------------------------------------------
// post, cancel, close, invalidate_all
// ---------------------------------------------------------------------------------------------

/// allow-verbose: the refusals are the design; the sketch has no body yet.
/// post: the owner signs (a keypair, a bunker vault through a checked intent, or a Squads vault
/// through a proposal). Takes the next order number from the profile, creates the order and its
/// escrow (rent from `rent_payer`, a signer), moves `amount` from the owner's account of
/// `sell_mint` to the escrow, and stores the terms. Refuses: a number other than `orders + 1`,
/// an expiry in the past, `auction_ends` after `expires_at`, `start_min_out < min_out`,
/// `min_out == 0`, `min_fill` of zero or above `amount`, the same mint twice, `receive` not the
/// owner's account of `buy_mint`, and a mint with a transfer hook, a non-transferable mint, or a
/// paused mint.
pub fn post(/* ... */) {}

/// cancel: the owner signs. Returns the escrow's rest to the owner's account of `sell_mint`, and
/// closes the escrow and the order, with their rent to `rent_payer`.
pub fn cancel(/* ... */) {}

/// close: anyone, once the order expired, was filled in full, or is at or below `stale`. Does
/// what `cancel` does. The owner's tokens go only to the owner's account.
pub fn close(/* ... */) {}

/// invalidate_all: the owner signs. `stale = orders`, so every order so far stops filling at once.
pub fn invalidate_all(/* ... */) {}

// ---------------------------------------------------------------------------------------------
// Later: a bracketed fill for fillers with no inventory (not in v1)
// ---------------------------------------------------------------------------------------------
//
// fill_begin gives first, and fill_end checks the payment after the filler's own instructions.
//  - Both are top-level. fill_begin reads the instructions sysvar and requires exactly one
//    fill_end of the same order after it, with no other order instruction between them.
//  - fill_begin sets a lock on the order, and fill_end clears it, so one order cannot open two
//    brackets that one payment satisfies.
//  - The payment goes to a receipt account that only this order owns, never to the owner's own
//    account. Another program's delivery to the owner, such as a pull mandate's `in`, then
//    cannot count toward this order. fill_end moves the receipt to `receive`.
// A filler with no inventory can also use v1 with a flash loan of the buy token.
