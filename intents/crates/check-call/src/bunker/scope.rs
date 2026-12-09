use sdp_intents_bunker_text::{
    bunker_account_len, bunker_scope_text, ScopeEdit, ScopeEffect, ScopeMode, ScopeRent, ScopeRule,
};
use sdp_intents_planner::Instruction;
use sdp_intents_registry_client::{borsh_bytes, instruction_discriminator};
use sdp_intents_spec::{AccountRole, Address};

use super::{
    meta, owner_key_account, BunkerAddresses, BunkerCall, EpochNonce, MessageWindow, OwnerKind, BUNKER_PROGRAM,
};

const SYSTEM_PROGRAM: Address = Address([0; 32]);
/// The bytes before the exemption threshold in the Rent sysvar's data.
const RENT_THRESHOLD: core::ops::Range<usize> = 8..16;

/// A change of a bunker's scope that its owner signs.
pub struct ScopeChange<'a> {
    pub owner: &'a Address,
    /// The bunker, and the vault that pays or gets back the rent.
    pub addresses: BunkerAddresses,
    pub owner_kind: OwnerKind,
    pub nonce: EpochNonce,
    pub cluster: &'a str,
    pub window: MessageWindow,
    pub add: &'a [ScopeRule<'a>],
    pub remove: &'a [ScopeRule<'a>],
    pub mode: ScopeMode,
    /// The entries that the bunker holds before the change.
    pub entries: usize,
    /// The Rent sysvar's data, which prices the account's change of size.
    pub rent_sysvar: &'a [u8],
}

impl ScopeChange<'_> {
    /// The entries after the change, or `None` when it removes more than the bunker holds.
    pub fn entries_after(&self) -> Option<usize> {
        self.entries.checked_sub(self.remove.len())?.checked_add(self.add.len())
    }

    fn rent(&self) -> Result<ScopeRent, String> {
        let after = self.entries_after().ok_or("the change removes more entries than the scope holds")?;
        let exempt = |entries| {
            bunker_account_len(entries)
                .and_then(|len| rent_exempt(self.rent_sysvar, len))
                .ok_or("the Rent sysvar does not price the bunker's account")
        };

        Ok(ScopeRent::between(exempt(self.entries)?, exempt(after)?))
    }
}

/// The rent-exempt balance of an account of `len` bytes, as the runtime prices it with a threshold
/// of 2 years or, after SIMD-0194, of 1. Another threshold is refused, because only these two have
/// an exact integer price.
pub fn rent_exempt(rent_sysvar: &[u8], len: usize) -> Option<u64> {
    let lamports_per_byte = u64::from_le_bytes(*rent_sysvar.first_chunk::<8>()?);
    let threshold = f64::from_le_bytes(*rent_sysvar.get(RENT_THRESHOLD)?.first_chunk::<8>()?).to_bits();
    let years = [(1.0f64, 1), (2.0f64, 2)].into_iter().find(|(known, _)| known.to_bits() == threshold)?.1;

    u64::try_from(len).ok()?.checked_add(128)?.checked_mul(lamports_per_byte)?.checked_mul(years)
}

/// The text of the change and its `scope` instruction, before the owner's signature.
pub fn scope_call(change: &ScopeChange<'_>) -> Result<BunkerCall, String> {
    let addresses = change.addresses;
    let edit = ScopeEdit { add: change.add, remove: change.remove, mode: change.mode };
    let after = change.entries_after().ok_or("the change removes more entries than the scope holds")?;
    let effect = ScopeEffect { entries_after: after, rent: change.rent()? };
    let text = bunker_scope_text(change.cluster, &addresses.vault, &edit, effect, &change.nonce, change.window);
    let names = |rules: &[ScopeRule<'_>]| {
        let count = u32::try_from(rules.len()).map_err(|_| "too many scope names".to_owned())?.to_le_bytes();
        rules.iter().try_fold(count.to_vec(), |mut bytes, rule| {
            bytes.extend(borsh_bytes(rule.to_string().as_bytes()).ok_or("a scope name is too long")?);

            Ok::<_, String>(bytes)
        })
    };
    let instruction = Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(addresses.bunker, AccountRole::Writable),
            meta(addresses.vault, AccountRole::Writable),
            meta(SYSTEM_PROGRAM, AccountRole::Readonly),
            owner_key_account(change.owner_kind, change.owner)?,
        ],
        data: [
            &instruction_discriminator("scope")[..],
            &[addresses.vault_index],
            &names(change.add)?,
            &names(change.remove)?,
            &[change.mode.get()],
            &change.window.issued_at().to_le_bytes(),
            &change.window.expires_at().to_le_bytes(),
        ]
        .concat(),
    };

    Ok(BunkerCall {
        text,
        instructions: vec![instruction],
        expires_at: change.window.expires_at(),
        compute_unit_limit: 1_400_000,
        loaded_accounts_data_size_limit: 1_000_000,
        new_signers: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rent_sysvar(lamports_per_byte_year: u64, threshold: f64) -> Vec<u8> {
        [&lamports_per_byte_year.to_le_bytes()[..], &threshold.to_le_bytes(), &[50]].concat()
    }

    /// The scope instruction takes no payer, so a relayer's key may sign or be written nowhere in it.
    #[test]
    fn a_scope_call_never_names_the_fee_payer() {
        let owner = Address([3; 32]);
        let nonce = sdp_intents_bunker_text::BunkerNonces::opened(&Address([4; 32]), &[5; 32]).epoch_nonce();
        let window = MessageWindow::new(100, 200, 100, super::super::MessageAge::DEFAULT).unwrap();
        let add = [ScopeRule::parse("org:ore.com").unwrap()];
        let rent_sysvar = rent_sysvar(3_480, 2.0);
        let change = ScopeChange {
            owner: &owner,
            addresses: BunkerAddresses::of(Address([6; 32]), 0).unwrap(),
            owner_kind: OwnerKind::Ed25519,
            nonce,
            cluster: "devnet",
            window,
            add: &add,
            remove: &[],
            mode: ScopeMode::Scoped,
            entries: 0,
            rent_sysvar: &rent_sysvar,
        };
        let call = scope_call(&change).unwrap();
        assert!(call.text.contains("\nadd: org:ore.com\n"), "{}", call.text);
        assert!(call.text.contains("Rent: up to 0.00089088 SOL from the vault"), "{}", call.text);

        let payer = Address([9; 32]);
        let mut instruction = call.instructions[0].clone();
        assert_eq!(crate::relay_payer::misplaced_fee_payer(&instruction, &payer), None);
        instruction.accounts[1].address = payer;
        assert_eq!(crate::relay_payer::misplaced_fee_payer(&instruction, &payer), Some(1));
    }

    #[test]
    fn the_rent_is_two_years_of_the_accounts_bytes() {
        assert_eq!(rent_exempt(&rent_sysvar(3_480, 2.0), 340), Some(3_257_280));
        assert_eq!(rent_exempt(&rent_sysvar(6_960, 1.0), 340), Some(3_257_280));
        assert_eq!(rent_exempt(&rent_sysvar(3_480, 1.5), 340), None);
        assert_eq!(rent_exempt(&[0; 8], 340), None);
    }
}
