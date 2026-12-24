pub use intents_builder::refusal::finish;

intents_builder::refusals! {
    /// A precondition of the upgrade that does not hold.
    pub enum Refusal {
        NotUpgradeable => (
            "notUpgradeable",
            "the program, its program data, or the buffer is not the upgradeable loader's",
        ),
        NotTheAuthority => ("notTheAuthority", "the signer is not the program's upgrade authority"),
        BufferAuthority => ("bufferAuthority", "the buffer's authority is not the signer"),
        NotMetadata => (
            "notMetadata",
            "the metadata account is not a mutable metadata account of the program, or the buffer is not a buffer",
        ),
    }
}
