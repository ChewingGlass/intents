//! `begin_inner_intent`, the Squads hook, takes a new account that signs as its intent scratch
//! account. It runs only by CPI, from a program that runs the intent's instructions and then calls
//! `end_intent`.

use anchor_lang::prelude::ErrorCode;
use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{AccountMeta, Instruction};
use intents_program_testing::{definitions, send_instructions};
use intents_spec::AccountRole;
use registry::intent_args::{AccountCount, EncodedNestedIntents};
use registry::RegistryError;

use crate::client::system_program;
use crate::intents::{publish_transfer, spec_address};
use crate::svm::{funded, lamports, svm, SOL};

/// `begin_inner_intent` runs only by CPI, from a program that runs its instructions and then calls
/// `end_intent`. At the top level it is refused, even with a new scratch account.
#[test]
fn a_top_level_begin_inner_intent_is_refused() {
    let mut svm = svm().unwrap();
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true).unwrap();
    let relay = funded(&mut svm, SOL).unwrap();
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/system.token.transfer@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "1" }} }}"#,
        relay.pubkey(),
        Address::new_unique(),
    );
    let documents = published.compile(&intent, &relay.pubkey()).unwrap();
    let new = Keypair::new();
    let args = registry::BeginInnerIntentArgs {
        intent: &documents.intent,
        outputs: &[],
        bumps: &[],
        builder_bumps: &[],
        layout: registry::SegmentLayout {
            rent_cap: 0,
            guarded_accounts: AccountCount::new(0),
            built: 0,
            expires_at: u64::MAX,
        },
        chain_len: AccountCount::new(0),
        instructions: &[],
        nested: EncodedNestedIntents::NONE,
        builder_program_data: AccountCount::new(0),
        labels: None,
        unchecked_outputs: registry::UncheckedOutputs::Allowed,
    };
    let documents = &published.accounts;
    let readonly = |address: &Address| AccountMeta { address: spec_address(address), role: AccountRole::Readonly };
    let accounts = [
        AccountMeta { address: spec_address(&relay.pubkey()), role: AccountRole::WritableSigner },
        readonly(&relay.pubkey()),
        readonly(&documents.interface_index),
        readonly(&documents.implementation_index),
        readonly(&documents.interface_version),
        readonly(&documents.implementation_version),
        AccountMeta { address: spec_address(&new.pubkey()), role: AccountRole::WritableSigner },
        readonly(&system_program()),
    ];
    let begin = Instruction {
        program: spec_address(&registry::ID),
        accounts: accounts.to_vec(),
        data: anchor_lang::InstructionData::data(&registry::instruction::BeginInnerIntent { args }),
    };

    let payer = spec_address(&relay.pubkey());
    let refused = |svm: &mut LiteSVM, begin: &Instruction, signers: &[&Keypair], code: anchor_lang::Error| {
        let failed = send_instructions(svm, &payer, std::slice::from_ref(begin), signers).unwrap_err();
        assert!(format!("{failed:?}").contains(&format!("{code:?}")), "{failed:?}");
    };
    refused(&mut svm, &begin, &[&relay, &new], RegistryError::InnerIntentAtTopLevel.into());

    let mut unsigned = begin.clone();
    unsigned.accounts[6].role = AccountRole::Writable;
    refused(&mut svm, &unsigned, &[&relay], ErrorCode::ConstraintSigner.into());

    let used = funded(&mut svm, SOL).unwrap();
    let mut not_new = begin;
    not_new.accounts[6].address = spec_address(&used.pubkey());
    refused(&mut svm, &not_new, &[&relay, &used], RegistryError::ScratchNotNew.into());

    assert_eq!(lamports(&svm, &new.pubkey()), 0);
}
