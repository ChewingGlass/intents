//! The types that prove the accounts of a verifier. Each accounts struct names them.

use core::marker::PhantomData;

use anchor_lang::prelude::*;
use intents_accounts::account::ProgramAccount;
pub use intents_accounts::account::{AddressOnly, Loaded};
pub use intents_accounts::loader::ProgramData;
use intents_vector_text::wallet::{Identity, Wallet};
use intents_vector_text::REGISTRY;
use pinocchio::account::Ref;

use crate::{SignatureScheme, VerifierProgram};

pub struct Registry;

impl Id for Registry {
    fn id() -> Address {
        REGISTRY
    }
}

/// An account that the Vector program of the verifier's cluster owns. Vector writes no
/// discriminator, so `Wallet` checks the layout.
pub struct VectorOwned<P>(PhantomData<P>);

impl<P: VerifierProgram> ProgramAccount for VectorOwned<P> {
    const OWNER: Address = P::VECTOR_PROGRAM;
    const DISCRIMINATOR: &'static [u8] = &[];
}

pub type VectorAccount<P> = Loaded<VectorOwned<P>>;

/// The Vector account itself, or the nonce account of a lane, as `Advance` lists it. It is a lane
/// when its address is not the address of the Vector account.
pub type NonceOrVector<P> = Loaded<VectorOwned<P>>;

pub fn wallet<P: VerifierProgram>(vector: &VectorAccount<P>) -> Result<Wallet> {
    Wallet::read(vector.address(), &vector.data()?, &P::DEPLOYMENT, P::Scheme::KEY_LEN)
}

/// The identity in `data`, the data of a Vector account of this verifier.
pub fn identity<P: VerifierProgram>(data: &[u8]) -> Result<Identity<'_>> {
    Identity::of_verifier(data, &P::DEPLOYMENT, P::Scheme::KEY_LEN)
}

/// A signature buffer of the verifier, which holds a signature and nothing else.
#[derive(Clone, Copy)]
pub struct SignatureBuffer<'a>(&'a AccountView);

impl<'a> SignatureBuffer<'a> {
    /// `account` as a buffer of `len` bytes. Only the verifier can change a buffer, and the runtime
    /// refuses a CPI back to the verifier, so the proof holds after the registry CPI.
    pub fn load<P: VerifierProgram>(account: &'a AccountView, len: usize) -> Option<Self> {
        // allow-account-check: this is the typed loader of a remaining account
        (account.owned_by(&P::ID) && account.data_len() == len).then_some(Self(account))
    }

    #[allow(clippy::disallowed_methods, reason = "`load` is the only constructor, and it checks the owner")]
    pub fn signature(&self) -> Result<Ref<'a, [u8]>> {
        self.0.try_borrow()
    }
}
