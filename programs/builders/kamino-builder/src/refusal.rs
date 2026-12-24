use intents_builder::refusal::common;
pub use intents_builder::refusal::finish;

intents_builder::refusals! {
    /// A precondition that the builder reads from the accounts and that does not hold.
    pub enum Refusal {
        AssetMismatch => ("assetMismatch", "the asset is not the token mint of the vault"),
        BelowMinimumDeposit => ("belowMinimumDeposit", "the amount is below the minimum deposit of the vault"),
        DepositCapReached => ("depositCapReached", "the deposit takes the vault above its deposit cap"),
        InsufficientBalance => (common::INSUFFICIENT_BALANCE, "the owner holds less of the asset than the amount"),
        SharesBelowMinimum => ("sharesBelowMinimum", "the vault mints fewer shares than the minimum for this amount"),
        NoReserves => ("noReserves", "the vault allocates to no reserve"),
        InsufficientLiquidity => (
            common::INSUFFICIENT_LIQUIDITY,
            "the vault and its reserves hold less liquidity than the withdrawal needs",
        ),
        AmountBelowMinimum => ("amountBelowMinimum", "the shares are worth less than the minimum amount"),
        ReserveClosed => ("reserveClosed", "klend takes no deposits or withdrawals in this reserve now"),
        NotWrappedSol => ("notWrappedSol", "the asset is SOL, and the reserve does not hold wrapped SOL"),
    }
}
