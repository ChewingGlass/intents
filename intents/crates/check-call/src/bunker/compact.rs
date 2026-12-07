use sdp_intents_bunker_wire::Invocation;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

pub struct CompactPayload<'a> {
    pub invocation: &'a [u8],
    pub accounts: &'a [Address],
    pub authorization: &'a [u8],
}

pub fn compact_invocation(data: &[u8], accounts: &[Address]) -> Result<Option<Invocation>, String> {
    compact_payload(data, accounts)?
        .map(|payload| Invocation::decode(payload.invocation, payload.accounts).map_err(|error| error.to_string()))
        .transpose()
}

pub fn compact_payload<'a>(data: &'a [u8], accounts: &'a [Address]) -> Result<Option<CompactPayload<'a>>, String> {
    let (offset, first_account) = if data.starts_with(&instruction_discriminator("execute_compact")) {
        (8, 4)
    } else if data.starts_with(&instruction_discriminator("execute_compact_with_fee")) {
        let mint = accounts.get(5).ok_or("the payment has no mint account")?;
        (16, if *mint == Address([0; 32]) { 6 } else { 9 })
    } else {
        return Ok(None);
    };
    let (length, bytes) =
        data.get(offset..).and_then(|bytes| bytes.split_first_chunk::<4>()).ok_or("the invocation has no length")?;
    let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| "the invocation is too large")?;
    let (invocation, authorization) = bytes.split_at_checked(length).ok_or("the invocation ends early")?;
    let accounts = accounts.get(first_account..).ok_or("the invocation has no check accounts")?;

    Ok(Some(CompactPayload { invocation, accounts, authorization }))
}
