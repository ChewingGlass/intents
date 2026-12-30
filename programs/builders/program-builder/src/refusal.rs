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
            "the metadata account is not a mutable metadata account of the program, or the buffer has no header",
        ),
        EmptyIdl => ("emptyIdl", "the buffer holds no IDL bytes after its header"),
        RentAboveCap => ("rentAboveCap", "the larger IDL needs more rent than the rent cap"),
        GrowsTooMuch => (
            "idlGrowsTooMuch",
            "the IDL grows the metadata account by more than 10,240 bytes, the most that one transaction can add; extend the metadata account with Program Metadata's extend first",
        ),
    }
}
