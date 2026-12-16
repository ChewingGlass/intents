//! The client of a Vector span and flow that the tests build: the checked span, the flow's staged
//! steps and the relay payment.

use core::num::NonZeroU64;

use anchor_lang::Address;
use intents_inner_intent::REGISTRY;
use intents_render::AtomicFlowText;
use intents_spec::Address as SpecAddress;
use solana_instruction::{AccountMeta, Instruction};
use vector_signer::{Approval, Options};

use intents_vector_text::flow::{BEGIN_FLOW_STEP, FLOW_INVOCATION};
use intents_vector_text::passthrough::PASSTHROUGH;
use intents_vector_text::transaction::INSTRUCTIONS_SYSVAR;
use intents_vector_text::{SYSTEM_TRANSFER, VECTOR_ID};

/// One checked plan and the canonical registry text with its validity window.
pub struct CheckedSpan {
    pub instructions: Vec<Instruction>,
    pub invocation: Vec<u8>,
    pub check_accounts: Vec<AccountMeta>,
    pub end: Instruction,
    /// The relay payment, after `end_intent`. A flow takes it on its last span only.
    pub payment: Option<Instruction>,
    pub text: String,
}

impl CheckedSpan {
    pub fn passthrough(&self) -> Vec<Instruction> {
        self.instructions.iter().chain(core::iter::once(&self.end)).chain(&self.payment).cloned().collect()
    }

    /// The last call in the Passthrough of a single span or of a flow's last span, after `end_intent`.
    pub fn relay_payment(&self, system: Address, payer: Address, amount: NonZeroU64) -> Result<Instruction, String> {
        if self.check_accounts.first().is_none_or(|meta| meta.pubkey != payer || !meta.is_signer) {
            return Err(String::from("the relay payment must name the checked signing payer"));
        }

        Ok(Instruction {
            program_id: Address::default(),
            accounts: vec![AccountMeta::new(system, true), AccountMeta::new(payer, false)],
            data: [&SYSTEM_TRANSFER[..], &amount.get().to_le_bytes()].concat(),
        })
    }

    fn check_mode(&self, vector_only: bool, signer: &Address, other: &Address) -> Result<(), String> {
        if self.instructions.is_empty()
            || self.instructions.iter().any(|ix| (ix.program_id == VECTOR_ID) != vector_only)
        {
            return Err(String::from("a flow needs nonempty spans with the same signing mode"));
        }

        let signs = |address| {
            self.instructions.iter().flat_map(|ix| &ix.accounts).any(|meta| meta.is_signer && &meta.pubkey == address)
        };
        if !signs(signer) || signs(other) {
            return Err(String::from("a flow span must use its selected Vector signing address"));
        }

        Ok(())
    }
}

/// The first Passthrough runs through the SDK. The following steps go in `Options::after`.
pub struct Flow {
    pub first: Vec<Instruction>,
    pub after: Vec<Instruction>,
    pub check_accounts: Vec<AccountMeta>,
    pub invocation: Vec<u8>,
    pub text: String,
}

impl Flow {
    pub fn from_spans(
        spans: &[CheckedSpan],
        approval: &mut Approval<'_, '_>,
        scope: &Address,
        payer: &Address,
        issued_at: u64,
    ) -> Result<Self, String> {
        let [first, later @ ..] = spans else { return Err(String::from("a flow needs at least two spans")) };
        if later.is_empty() {
            return Err(String::from("a flow needs at least two spans"));
        }

        let count = u8::try_from(spans.len()).map_err(|error| format!("{error}"))?;
        let first_count = u8::try_from(first.check_accounts.len()).map_err(|error| format!("{error}"))?;
        let vector_only = first.instructions.first().is_some_and(|ix| ix.program_id == VECTOR_ID);
        let vector = approval.signer.address();
        let system = approval.signer.system_address();
        let [signer, other] = if vector_only { [vector, system] } else { [system, vector] };
        let mut text = AtomicFlowText::new(&SpecAddress(signer.to_bytes()));
        let mut after = Vec::new();
        let mut accounts = first.check_accounts.clone();

        for span in spans {
            span.check_mode(vector_only, &signer, &other)?;
            text.push(&span.text).map_err(|error| format!("{error}"))?;
        }

        for span in later {
            after.extend(stage(span, approval, scope, payer, issued_at)?);
            for meta in &span.check_accounts {
                if !accounts.iter().any(|known| known.pubkey == meta.pubkey) {
                    accounts.push(meta.clone());
                }
            }
        }

        Ok(Self {
            first: first.passthrough(),
            after,
            check_accounts: accounts,
            invocation: [&[FLOW_INVOCATION, count, first_count], first.invocation.as_slice()].concat(),
            text: text.finish(),
        })
    }
}

fn stage(
    span: &CheckedSpan,
    approval: &mut Approval<'_, '_>,
    scope: &Address,
    payer: &Address,
    issued_at: u64,
) -> Result<[Instruction; 2], String> {
    let vector = approval.signer.address();
    let nonce = approval.nonce_account.map_or(vector, |(address, _)| address);
    let accounts = [vector, INSTRUCTIONS_SYSVAR, REGISTRY, nonce, *scope]
        .map(|key| AccountMeta::new_readonly(key, false))
        .into_iter()
        .chain(span.check_accounts.iter().cloned())
        .collect();
    let text_hash = solana_sha256_hasher::hash(span.text.as_bytes()).to_bytes();
    let data = [&[BEGIN_FLOW_STEP][..], &issued_at.to_le_bytes(), &text_hash, &span.invocation].concat();
    let mut at = approval.signer.at(approval.nonce);
    at.nonce_account = approval.nonce_account;
    let instructions = vector_signer::prepare(&[at], payer, &span.passthrough(), &Options::default())
        .and_then(|prepared| prepared.finish(&[[]]))
        .map_err(|error| format!("{error}"))?;
    let verify = instructions.first().ok_or_else(|| String::from("the SDK returned no verify"))?;
    let begin = Instruction { program_id: verify.program_id, accounts, data };
    let passthrough = instructions
        .into_iter()
        .find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH]))
        .ok_or_else(|| String::from("the SDK returned no passthrough"))?;

    Ok([begin, passthrough])
}
