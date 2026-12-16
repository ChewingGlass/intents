//! The Whirlpool program, and the instruction that deposits by token amounts.

use crate::Address;

pub const WHIRLPOOL_PROGRAM: Address = Address([
    14, 3, 104, 95, 142, 144, 144, 83, 228, 88, 18, 28, 102, 245, 167, 106, 237, 199, 112, 106, 161, 28, 130, 248, 170,
    149, 42, 143, 43, 120, 121, 169,
]);
pub const INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2: [u8; 8] = [239, 251, 9, 124, 210, 198, 53, 43];
