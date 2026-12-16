//! One span of an intent: the `Passthrough` that runs it, checked against the compact invocation,
//! and the data of the registry's `begin_inner_intent` that it expands to.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use intents_spec::Address as SpecAddress;
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::accounts::{PassedAccount, ScopeRoles};
use crate::compact::{self, Documents};
use crate::passthrough::{Passthrough, SigningMode};
use crate::shape::Shape;
use crate::span::{self, EndCall};
use crate::wallet::Wallet;

/// The fixed accounts of `begin_inner_intent` that a span reads.
const FEE_PAYER: usize = 0;
const RENT_PAYER: usize = 1;
const SCRATCH: usize = 6;
/// The accounts of the span follow the eight fixed accounts of `begin_inner_intent`.
const INDEXED: usize = 8;

/// The inputs of one span. `accounts` are the accounts of `begin_inner_intent` in order.
pub struct SpanRequest<'a> {
    pub invocation: &'a [u8],
    pub accounts: &'a [PassedAccount],
    pub documents: Documents<'a>,
    pub allow_relay: bool,
}

pub struct Operation {
    pub check: Vec<u8>,
    pub mode: SigningMode,
    /// The span runs Vector's `Close` of the wallet's Vector account.
    pub closes_vector: bool,
    pub relay: Option<Relay>,
    end: EndCall,
    payer: Address,
    scratch: Address,
}

/// The relay fee that the span pays to its fee payer.
#[derive(Clone, Copy)]
pub struct Relay {
    pub amount: NonZeroU64,
    pub recipient: SpecAddress,
}

impl Operation {
    pub fn check(shape: &Shape<'_>, wallet: &Wallet, request: SpanRequest<'_>) -> Result<Self, ProgramError> {
        let accounts = request.accounts;
        let (Some(payer), Some(rent), Some(scratch), Some(indexed)) =
            (accounts.get(FEE_PAYER), accounts.get(RENT_PAYER), accounts.get(SCRATCH), accounts.get(INDEXED..))
        else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        let pays_fee = [wallet.address(), wallet.system()].contains(&&payer.address);
        if pays_fee || &rent.address == wallet.address() {
            return Err(ProgramError::InvalidArgument);
        }

        let passthrough = Passthrough::try_from(shape.operation.data())?;
        let invocation = compact::decode(request.invocation, accounts)?;
        let passed = invocation.passed_span().map_err(|_| ProgramError::InvalidInstructionData)?;
        let terms = span::Terms {
            count: passed.call_count(),
            writes: passed.writes(),
            payer: &payer.address,
            rent_payer: &rent.address,
            allow_relay: request.allow_relay,
        };

        let span = span::build(shape, passthrough, indexed, wallet, terms)?;
        let program = shape.operation.program_id();
        let check = compact::expand(&passed, &request.documents, &span.instructions, span.mode, program)?;
        let relay = span.fee.map(|amount| Relay { amount, recipient: SpecAddress(payer.address.to_bytes()) });

        Ok(Self {
            check,
            mode: span.mode,
            closes_vector: span.closes_vector,
            relay,
            end: span.end,
            payer: payer.address,
            scratch: scratch.address,
        })
    }

    /// The relay fee that the guard counts as an outflow of the span.
    pub fn declared_outflow(&self) -> Option<NonZeroU64> {
        self.relay.map(|relay| relay.amount)
    }

    /// Refuses an `end_intent` that misses an account that the registry's check guards.
    pub fn check_end<'g>(
        &'g self,
        shape: &Shape<'_>,
        guarded: impl Iterator<Item = &'g Address> + Clone,
        scope: &ScopeRoles,
    ) -> Result<(), ProgramError> {
        self.end.check_accounts(&shape.operation, [&self.payer, &self.scratch], guarded, scope)
    }
}
