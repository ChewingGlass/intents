use sha2::{Digest, Sha256};

use sdp_intents_planner::{Instruction, Transaction};
use sdp_intents_spec::Address;

/// The runtime hashes the compiled account flags, including any payer and writable promotion.
pub fn bind_message(
    transaction: &mut Transaction,
    compiled: &Transaction,
    verifier: &Address,
    nonce: &[u8; 32],
) -> Result<(), String> {
    let position = compiled.instructions.iter().position(|ix| &ix.program == verifier).ok_or("missing Verify")?;
    let advance = u16::try_from(position.saturating_add(1)).map_err(crate::text)?;
    let mut digest = Sha256::new();
    for (index, instruction) in compiled.instructions.iter().enumerate() {
        if index != position {
            hash_instruction(&mut digest, instruction)?;
        }
    }

    let transcript = digest.chain_update(advance.to_le_bytes()).finalize();
    let message: [u8; 32] =
        Sha256::new().chain_update(transcript).chain_update(nonce).chain_update([0]).finalize().into();
    let verify = transaction.instructions.iter_mut().find(|ix| &ix.program == verifier).ok_or("missing Verify")?;
    let account = verify.accounts.get_mut(1).ok_or("missing Verify message account")?;
    account.address = Address(message);

    Ok(())
}

fn hash_instruction(digest: &mut Sha256, instruction: &Instruction) -> Result<(), String> {
    digest.update(u16::try_from(instruction.accounts.len()).map_err(crate::text)?.to_le_bytes());
    for account in &instruction.accounts {
        let flags = u8::from(account.role.signer()) | (u8::from(account.role.writable()) << 1);
        digest.update([flags]);
        digest.update(account.address.0);
    }

    digest.update(instruction.program.0);
    digest.update(u16::try_from(instruction.data.len()).map_err(crate::text)?.to_le_bytes());
    digest.update(&instruction.data);

    Ok(())
}
