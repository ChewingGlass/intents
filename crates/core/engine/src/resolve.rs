//! Derives the address of each account of a recipe. One pass derives every account that the chain's
//! data allows, and names the accounts whose data the next pass needs.

use intents_spec::wire::{Accounts, Seeds};
#[cfg(not(target_os = "solana"))]
use intents_spec::ComputeNode;
use intents_spec::Range;
#[cfg(not(target_os = "solana"))]
use intents_spec::StatedSigners;
use intents_spec::{AccountV1, NameV1};
use intents_spec::{Address, AddressSource, Index, NameAddress, Segment, SpecError};

use crate::documents::Documents;
use crate::pda::{self, ASSOCIATED_TOKEN_PROGRAM, MAX_SEEDS};
use crate::value::{Bytes, Context};
use crate::{Chain, EngineError};

/// An implementation has at most 32 accounts.
const MAX_ACCOUNTS: usize = 32;

/// The address of each account of a recipe, in implementation order, and the bump of each program address.
/// It is about 1 KB, so a program can hold it in one stack frame.
pub(crate) struct Addresses {
    slots: [Address; MAX_ACCOUNTS],
    resolved: AccountSet,
    bumps: [u8; MAX_ACCOUNTS],
    /// The program addresses whose bump the caller stated, which derive with one hash.
    stated: AccountSet,
    /// The bumps of a builder's program addresses in borsh, a `u32` length then each bump, which a
    /// builder call names as `{builder.bumps}`.
    builder_bumps: [u8; BUILDER_BUMPS_LEN],
    builder_bumps_len: usize,
    pub(crate) stated_intent: Option<crate::stated::StatedVersions>,
}

/// A borsh `Vec<u8>` of at most 32 bumps.
const BUILDER_BUMPS_LEN: usize = 4 + MAX_ACCOUNTS;

impl Default for Addresses {
    fn default() -> Self {
        Self {
            slots: [Address::default(); MAX_ACCOUNTS],
            resolved: AccountSet::default(),
            bumps: [0; MAX_ACCOUNTS],
            stated: AccountSet::default(),
            builder_bumps: [0; BUILDER_BUMPS_LEN],
            builder_bumps_len: 4,
            stated_intent: None,
        }
    }
}

impl Addresses {
    pub(crate) fn get(&self, account: Index<Accounts>) -> Option<&Address> {
        self.resolved.contains(account).then(|| self.slots.get(usize::from(account))).flatten()
    }

    pub(crate) fn resolved(&self) -> impl Iterator<Item = &Address> + '_ {
        self.resolved.iter().filter_map(|account| self.get(account))
    }

    fn set(&mut self, account: Index<Accounts>, derived: Derived) {
        if let (Some(slot), Some(bump)) =
            (self.slots.get_mut(usize::from(account)), self.bumps.get_mut(usize::from(account)))
        {
            *slot = derived.address;
            *bump = derived.bump.unwrap_or(0);
            self.resolved.insert(account);
        }
    }

    /// Sets an address and keeps the account's bump, which `state_bump` stated.
    #[cfg(not(target_os = "solana"))]
    pub(crate) fn set_address(&mut self, account: Index<Accounts>, address: Address) {
        if let Some(slot) = self.slots.get_mut(usize::from(account)) {
            *slot = address;
            self.resolved.insert(account);
        }
    }

    pub(crate) fn bump(&self, account: Index<Accounts>) -> Option<u8> {
        self.bumps.get(usize::from(account)).copied()
    }

    pub(crate) fn stated_bump(&self, account: Index<Accounts>) -> Option<u8> {
        self.stated.contains(account).then(|| self.bump(account)).flatten()
    }

    /// `None` when there are more bumps than the buffer holds.
    pub(crate) fn state_builder_bumps(&mut self, bumps: &[u8]) -> Option<()> {
        let len = u32::try_from(bumps.len()).ok()?;
        let end = bumps.len().checked_add(4)?;
        self.builder_bumps.get_mut(..4)?.copy_from_slice(&len.to_le_bytes());
        self.builder_bumps.get_mut(4..end)?.copy_from_slice(bumps);
        self.builder_bumps_len = end;

        Some(())
    }

    pub(crate) fn builder_bumps(&self) -> &[u8] {
        self.builder_bumps.get(..self.builder_bumps_len).unwrap_or_default()
    }

    pub(crate) fn state_bump(&mut self, account: Index<Accounts>, bump: u8) {
        if let Some(slot) = self.bumps.get_mut(usize::from(account)) {
            *slot = bump;
            self.stated.insert(account);
        }
    }
}

/// An account's address, and its bump when it is a program address.
#[derive(Clone, Copy)]
pub(crate) struct Derived {
    address: Address,
    bump: Option<u8>,
}

impl Derived {
    fn plain(address: Address) -> Self {
        Self { address, bump: None }
    }
}

/// A set of account indexes of an implementation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AccountSet(u32);

impl AccountSet {
    pub(crate) fn contains(self, account: Index<Accounts>) -> bool {
        self.0 & bit(account) != 0
    }

    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn iter(self) -> impl Iterator<Item = Index<Accounts>> {
        (0u8..32).map(Index::new).filter(move |account| self.contains(*account))
    }

    pub(crate) fn len(self) -> usize {
        self.iter().count()
    }

    pub(crate) fn insert(&mut self, account: Index<Accounts>) {
        self.0 |= bit(account);
    }

    /// Adds an account unless the set holds another account at the same address, so that a fetch
    /// asks for each address once.
    fn insert_address(&mut self, account: Index<Accounts>, addresses: &Addresses) {
        let address = addresses.get(account);
        let known = self.iter().any(|other| addresses.get(other) == address);

        if !known {
            self.insert(account);
        }
    }
}

fn bit(account: Index<Accounts>) -> u32 {
    1u32.checked_shl(u32::from(u8::from(account))).unwrap_or(0)
}

impl Documents<'_> {
    /// Derives every address that the chain's data allows, and keeps those already derived. It
    /// returns the accounts whose data the next pass needs, with every `read` account that is
    /// resolved and not loaded.
    pub(crate) fn derive_addresses<C: Chain>(
        &self,
        addresses: &mut Addresses,
        chain: &C,
    ) -> Result<AccountSet, EngineError> {
        let accounts = self.implementation.accounts()?;

        if accounts.len() > MAX_ACCOUNTS {
            return Err(EngineError::Spec(SpecError::OutOfBounds));
        }

        let mut missing = AccountSet::default();

        for (account, index) in accounts.iter().zip((0u8..).map(Index::new)) {
            if addresses.get(index).is_some() {
                continue;
            }

            let derived = Context::new(*self, addresses, chain).derive(account, index);

            match derived {
                Ok(derived) => addresses.set(index, derived),
                Err(EngineError::MissingData { account }) => missing.insert_address(account, addresses),
                Err(EngineError::Unresolved { .. }) => {}
                Err(error) => return Err(error),
            }
        }

        self.add_unread_accounts(&mut missing, addresses, chain)?;

        Ok(missing)
    }

    /// The first account that is not resolved. Every wait ends at the data of a resolved account,
    /// so once nothing is missing, every account is resolved.
    pub(crate) fn first_unresolved(&self, addresses: &Addresses) -> Result<Option<Index<Accounts>>, EngineError> {
        let count = self.implementation.accounts()?.len();

        Ok((0u8..).take(count).map(Index::new).find(|account| addresses.get(*account).is_none()))
    }

    fn add_unread_accounts<C: Chain>(
        &self,
        missing: &mut AccountSet,
        addresses: &Addresses,
        chain: &C,
    ) -> Result<(), EngineError> {
        for instruction in self.implementation.instructions()? {
            for segment in self.implementation.instruction_segments(instruction)? {
                let Segment::AccountBytes { account, .. } = segment.decode()? else {
                    continue;
                };

                if addresses.get(account).is_some_and(|address| chain.account(address).is_none()) {
                    missing.insert_address(account, addresses);
                }
            }
        }

        // Only a read recipe computes, and no program runs one, so a program never reads a node.
        #[cfg(not(target_os = "solana"))]
        for node in self.implementation.compute_nodes()? {
            let account = match node.node()? {
                ComputeNode::Field { account, .. }
                | ComputeNode::Exists { account, .. }
                | ComputeNode::Rent { sysvar: account, .. } => account,
                ComputeNode::Value { .. }
                | ComputeNode::Len { .. }
                | ComputeNode::Add { .. }
                | ComputeNode::Sub { .. }
                | ComputeNode::Equals { .. }
                | ComputeNode::And { .. }
                | ComputeNode::Or { .. }
                | ComputeNode::MulDiv { .. }
                | ComputeNode::Select { .. }
                | ComputeNode::Ensure { .. } => continue,
            };

            if addresses.get(account).is_some_and(|address| chain.account(address).is_none()) {
                missing.insert_address(account, addresses);
            }
        }

        Ok(())
    }
}

impl<C: Chain> Context<'_, C> {
    fn derive(&self, account: &AccountV1, index: Index<Accounts>) -> Result<Derived, EngineError> {
        match account.address()? {
            AddressSource::Value { value, .. } => self.address(value).copied().map(Derived::plain),
            AddressSource::Static { address, .. } => self.static_address(address).copied().map(Derived::plain),
            AddressSource::Pda { program, seeds, .. } => self.pda(self.address(program)?, seeds, index),
            AddressSource::Ata { owner, mint, token_program } => {
                let [owner, mint, token_program] =
                    [owner, mint, token_program].map(|value| self.address(value)).map(|address| address.copied());
                let (owner, mint, token_program) = (owner?, mint?, token_program?);

                self.program_address(&pda::ata_seeds(&owner, &mint, &token_program), &ASSOCIATED_TOKEN_PROGRAM, index)
            }
            AddressSource::AccountBytes { account, owner, offset, .. } => {
                let data = self.account_data(account, owner)?;
                let bytes = data.get(usize::from(offset.get())..).and_then(<[u8]>::first_chunk::<32>);
                let short = EngineError::ShortData { account };

                bytes.map(|bytes| Derived::plain(Address(*bytes))).ok_or(short)
            }
        }
    }

    /// The address of a name. A program address costs a search for its canonical bump, because no
    /// plan states the bump of a name.
    pub(crate) fn name_address(&self, name: &NameV1) -> Result<Address, EngineError> {
        match name.address()? {
            NameAddress::Pda { program, seeds } => {
                let seeds = self.documents.implementation.seeds_in(seeds)?;
                let mut parts = [Bytes::EMPTY; MAX_SEEDS];
                let parts = parts.get_mut(..seeds.len()).ok_or(EngineError::BadName)?;

                for (part, seed) in parts.iter_mut().zip(seeds) {
                    *part = self.segment(seed)?;
                }

                pda::find(parts, self.address(program)?).map(|found| found.address).ok_or(EngineError::BadName)
            }
            NameAddress::Value { value, .. } => self.address(value).copied(),
        }
    }

    /// The address of the stated intent's signer at `position`: the program address of the declared
    /// seeds and the byte `first_signer_seed + position`.
    #[cfg(not(target_os = "solana"))]
    pub(crate) fn stated_signer(&self, signers: StatedSigners, position: u8) -> Result<Address, EngineError> {
        let seeds = self.documents.implementation.seeds_in(signers.seeds)?;
        let index = [signers.first_signer_seed.checked_add(position).ok_or(EngineError::BadStatedSigner)?];
        let mut parts = [Bytes::EMPTY; MAX_SEEDS];
        let count = seeds.len().checked_add(1).ok_or(EngineError::BadStatedSigner)?;
        let parts = parts.get_mut(..count).ok_or(EngineError::BadStatedSigner)?;

        for (part, seed) in parts.iter_mut().zip(seeds) {
            *part = self.segment(seed)?;
        }

        if let Some(last) = parts.last_mut() {
            *last = Bytes::borrowed(&index);
        }

        let program = self.address(signers.program)?;

        pda::find(parts, program).map(|found| found.address).ok_or(EngineError::BadStatedSigner)
    }

    fn pda(&self, program: &Address, seeds: Range<Seeds>, account: Index<Accounts>) -> Result<Derived, EngineError> {
        let bad_seeds = EngineError::BadSeeds { account };
        let seeds = self.documents.implementation.seeds_in(seeds)?;
        let mut parts = [Bytes::EMPTY; MAX_SEEDS];
        let parts = parts.get_mut(..seeds.len()).ok_or(bad_seeds)?;

        for (part, seed) in parts.iter_mut().zip(seeds) {
            *part = self.segment(seed)?;
        }

        self.program_address(parts, program, account)
    }

    /// One hash with the bump that the caller stated, or else a search for the canonical bump.
    fn program_address(
        &self,
        seeds: &[Bytes<'_>],
        program: &Address,
        account: Index<Accounts>,
    ) -> Result<Derived, EngineError> {
        let bad_seeds = EngineError::BadSeeds { account };

        match self.addresses.stated_bump(account) {
            Some(bump) => pda::with_bump(seeds, bump, program).map(|address| Derived { address, bump: Some(bump) }),
            None => pda::find(seeds, program).map(|found| Derived { address: found.address, bump: Some(found.bump) }),
        }
        .ok_or(bad_seeds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    const VAULT: &str = "Vau1tAqmKCSRYZ9JYTUHiNpw6ULhe4bvfKnX2KfjS7h";
    const VAULT_PROGRAM: &str = "KvauGMspG5k6rtzrqqn7WNn3oZdyKqLKwK2XWQ8FLjd";

    /// The vault's authority is the 32 bytes at offset 8 of the vault, and the deposit goes to the
    /// authority's token account and a PDA of the depositor.
    fn vault_implementation() -> String {
        format!(
            r#"{{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/vault-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1",
  "message": "deposit {{inputs.amount}} {{inputs.mint}} for {{inputs.to}}; memo {{inputs.memo}}",
  "recipe": {{
    "kind": "static",
    "accounts": [
      {{ "name": "from", "address": "{{inputs.from}}", "signer": true }},
      {{ "name": "vault", "address": "{VAULT}" }},
      {{ "name": "authority", "address": {{ "read": {{ "account": "{{accounts.vault}}", "owner": "{VAULT_PROGRAM}", "offset": "8" }} }} }},
      {{ "name": "authorityAta", "writable": true,
         "address": {{ "ata": {{ "owner": "{{accounts.authority}}", "mint": "{{inputs.mint}}", "tokenProgram": "{TOKEN_PROGRAM}" }} }} }},
      {{ "name": "receipt", "writable": true,
         "address": {{ "pda": {{ "program": "{VAULT_PROGRAM}", "seeds": [
           {{ "value": "receipt", "encoding": "utf8" }},
           {{ "value": "{{inputs.from}}", "encoding": "address" }},
           {{ "value": "{{inputs.amount}}", "encoding": "u64le" }}
         ] }} }} }}
    ],
    "instructions": [
      {{ "program": "{VAULT_PROGRAM}", "accounts": ["from", "vault", "authority", "authorityAta", "receipt"],
         "data": [{{ "value": "01", "encoding": "hex" }}] }}
    ]
  }}
}}"#
        )
    }

    fn vault_intent() -> String {
        INTENT_SPL_TRANSFER.replace("chewing.glass/splToken.transfer@^1", "chewing.glass/vault-transfer@^1")
    }

    fn vault_data(authority: &Address) -> Vec<u8> {
        [&[0u8; 8][..], &authority.0, &[0; 16]].concat()
    }

    #[test]
    fn an_account_bytes_address_waits_for_one_fetch() {
        let documents = Compiled::compile(&vault_implementation(), &vault_intent());
        let authority = address(TO);
        let mut source = MapChain::default();
        source.insert(address(VAULT), address(VAULT_PROGRAM), vault_data(&authority));

        let mut first = documents.recipe().unwrap();

        assert_eq!(missing_of(first.resolve(&MapChain::default()).unwrap()), [address(VAULT)]);
        assert!(
            first.address(intents_spec::Index::new(0)).is_some()
                && first.address(intents_spec::Index::new(2)).is_none()
        );

        let resolved = resolve_with_fetches(documents.recipe().unwrap(), &mut MapChain::default(), &source);
        let seeds = [&b"receipt"[..], &address(FROM).0, &100_000_000u64.to_le_bytes()];
        let program = solana_address::Address::new_from_array(address(VAULT_PROGRAM).0);
        let (receipt, _) = solana_address::Address::find_program_address(&seeds, &program);

        assert_eq!(resolved.fetches, 1);
        assert_eq!(resolved.recipe.address(intents_spec::Index::new(2)), Some(&authority));
        assert_eq!(resolved.recipe.address(intents_spec::Index::new(3)), Some(&find_ata(TO, USDC, TOKEN_PROGRAM)));
        assert_eq!(resolved.recipe.address(intents_spec::Index::new(4)), Some(&Address(receipt.to_bytes())));
    }

    #[test]
    fn a_read_joins_the_fetch_of_the_account_bytes_address() {
        let mint = r#"{ "name": "mint", "address": "{inputs.mint}" },
      { "name": "vault","#;
        let read = format!(
            r#"{{ "read": {{ "account": "{{accounts.mint}}", "owner": "{TOKEN_PROGRAM}", "offset": "44", "length": "1" }} }}"#
        );
        let implementation = vault_implementation().replace(r#"{ "name": "vault","#, mint).replace(
            r#"[{ "value": "01", "encoding": "hex" }]"#,
            &format!(r#"[{{ "value": "01", "encoding": "hex" }}, {read}]"#),
        );
        let documents = Compiled::compile(&implementation, &vault_intent());
        let mut source = MapChain::default();
        source.insert(address(VAULT), address(VAULT_PROGRAM), vault_data(&address(TO)));
        source.insert(address(USDC), address(TOKEN_PROGRAM), mint_data(6));

        let mut first = documents.recipe().unwrap();

        assert_eq!(missing_of(first.resolve(&MapChain::default()).unwrap()), [address(USDC), address(VAULT)]);
        assert_eq!(resolve_with_fetches(documents.recipe().unwrap(), &mut MapChain::default(), &source).fetches, 1);
    }

    #[test]
    fn an_account_bytes_address_refuses_an_account_of_another_owner() {
        let documents = Compiled::compile(&vault_implementation(), &vault_intent());
        let mut recipe = documents.recipe().unwrap();
        let mut chain = MapChain::default();
        chain.insert(address(VAULT), address(TOKEN_PROGRAM), vault_data(&address(TO)));

        assert!(recipe
            .resolve(&chain)
            .is_err_and(|error| error == EngineError::WrongOwner { account: intents_spec::Index::new(1) }));
    }

    #[test]
    fn the_address_table_fits_a_stack_frame() {
        assert!(core::mem::size_of::<Addresses>() <= 1_176);
    }
}
