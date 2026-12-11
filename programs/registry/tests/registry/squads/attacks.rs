//! The shapes of the attacks that an audit proved against stored Squads checks and relayed bunker
//! calls, one test each. Each shape is refused, so a change that lets one through fails here.
//!
//! | Shape | Refused by |
//! | :-- | :-- |
//! | A check verifies a carried intent under another witness | the vote, the read's match, `verify_intent_v1` |
//! | A witness builds the instructions but is not what the checks verify | `begin_intent` of the vote |
//! | A relayed intent spends the relayer's lamports | the bunker (`InnerIntent`), `Relay::parse` |
//! | A relayed intent makes the relayer pay its rent | the bunker (`InnerIntent`), `Relay::parse` |
//! | The stored message raises a write that no check states | the vote, the registry's guards |
//! | A text signed for one vault runs from another vault | the bunker's suffix, which names the index |

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_bunker_text::{bunker_message_suffix, MessageWindow};
use sdp_intents_check_call::check_call::CheckCall;
use sdp_intents_check_call::relay_payer::misplaced_fee_payer;
use sdp_intents_engine::{index_address, version_address};
use sdp_intents_message::MessageKey;
use sdp_intents_planner::AccountMeta;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{AccountRole, Address as SpecAddress, Intent};
use sdp_intents_squads::{ALL_PERMISSIONS, VOTE};
use squads_builder_layout::{ExpandedCheck, StoredCheck, StoredSegment};

use super::checked::{execute_directly, failed_in, store_and_approve, stored_read, Compact, CompactInstruction};
use super::*;
use crate::svm::send_plan;
use crate::token::{associated_token_account, set_mint, set_token_account};

/// A transfer of `amount` lamports from the vault, proposed at the next index, and the stored
/// message.
fn proposed_transfer(setup: &mut Setup, member: &Keypair, amount: u64) -> Result<Compact, Failure> {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}"#,
        setup.vault, setup.to,
    );
    let transaction = stated_text("token.transfer", "system.token.transfer", &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
    catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report)?;
    let plan = propose(setup, catalog, &transaction, &member.pubkey(), &[], &ProposalOptions::default())?;
    send_plan(&mut setup.svm, &plan, &[member])?;

    Compact::of_plan(&plan)
}

/// The message with its one check rewritten: `witness` is what the read and a vote show, and the
/// check holds `carried` as a carried step. The check names `flow` as the flow's implementation
/// version, a key that the message gains when it holds none.
fn with_carried_step(
    message: &Compact,
    witness: &[u8],
    carried: &[u8],
    flow: &SpecAddress,
) -> Result<Compact, Failure> {
    let bad = |error: squads_builder_layout::BadStoredCheck| failure(format!("{error:?}"));
    let flow_key = MessageKey { address: *flow, role: AccountRole::Readonly };
    let keys: Vec<MessageKey> = message.keys.iter().copied().chain([flow_key]).collect();
    let flow_index = u8::try_from(message.keys.len()).map_err(|error| failure(error.to_string()))?;
    let addresses = |instruction: &CompactInstruction| -> Result<Vec<SpecAddress>, Failure> {
        let address = |index: &u8| keys.get(usize::from(*index)).map(|key| key.address);

        instruction.accounts.iter().map(address).collect::<Option<_>>().ok_or_else(|| failure("no key".to_owned()))
    };
    let instructions = message
        .instructions
        .iter()
        .map(|instruction| {
            if StoredSegment::of(&instruction.data).is_none() {
                return Ok(instruction.clone());
            }

            let expanded = ExpandedCheck::read(&instruction.data, &addresses(instruction)?).map_err(bad)?;
            let check = expanded.check().map_err(bad)?;
            let mut accounts = instruction.accounts.clone();
            // The transaction, the binding signer and the registry, then the flow's version.
            accounts.insert(3, flow_index);
            let intent = [&[sdp_intents_spec::builder::CARRIED][..], carried].concat();
            let forged = StoredCheck { witness, intent: &intent, ..check };
            let changed = CompactInstruction { accounts, ..instruction.clone() };
            let data = forged.write(&addresses(&changed)?).map_err(bad)?;

            Ok(CompactInstruction { data, ..changed })
        })
        .collect::<Result<_, Failure>>()?;

    Ok(Compact { keys, instructions })
}

/// A member stores a check whose witness is the overdrawn transfer, which a vote shows with its
/// guards of 1 SOL, and whose carried step is the transfer of 2 SOL. The read's match, the vote and
/// the execution refuse it, whether the flow's account is any account of the registry or the
/// witness's own implementation version, which is no flow.
#[test]
fn a_check_verifies_a_carried_intent_under_another_witness() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = proposed_transfer(&mut setup, &member, 2 * SOL).unwrap();
    let shown = witness_documents(&setup, Transfer::Overdrawn, SOL).unwrap();
    let checked = witness_documents(&setup, Transfer::Static, 2 * SOL).unwrap().intent;
    let shown_version =
        version_address(DocumentKind::Implementation, Intent::parse(&shown.intent).unwrap().implementation());
    let interface_index = index_address(DocumentKind::Interface, Intent::parse(&checked).unwrap().interface());

    for (offset, flow, refusal) in [
        (1, interface_index.unwrap(), squads_builder::VerifyError::WrongAccount),
        (2, shown_version.unwrap(), squads_builder::VerifyError::NotAFlow),
    ] {
        let index = NEXT_INDEX + offset;
        let forged =
            with_carried_step(&honest.at_index(index, &setup).unwrap(), &shown.intent, &checked, &flow).unwrap();
        store_and_approve(&mut setup, index, &forged).unwrap();

        let read = stored_read(&setup, index).unwrap();
        assert_eq!(read.intent, shown.intent);
        let witness = shown.as_witness(read.rent_payer);
        let proposer = spec_address(&setup.proposer.pubkey());
        let matches =
            sdp_intents_program_testing::check_stated(&setup.svm, &witness, read.instructions_hash, proposer).unwrap();
        assert!(!matches);

        let vote = vote_plan_of(&setup, Vote::Execute, index, &member.pubkey(), Transfer::Overdrawn).unwrap_err();
        assert!(vote.to_string().contains("WitnessDiffers"), "{vote}");

        let failed = execute_directly(&mut setup, index, &forged, &member).unwrap_err();
        assert!(failed.is(refusal) && failed_in(&failed, &squads_builder::ID), "{failed}");
        assert_eq!(lamports(&setup.svm, &setup.to), 0);
    }
}

/// The overdrawn transfer of 1 SOL builds the same instructions as the stored transfer of 2 SOL, and
/// a vote names it as the witness in place of the stored check's intent. `begin_intent` refuses
/// it, because the vote's output binds what the check verifies.
#[test]
fn a_witness_that_builds_the_instructions_is_not_what_the_check_verifies() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    proposed_transfer(&mut setup, &member, 2 * SOL).unwrap();
    let honest = witness_documents(&setup, Transfer::Static, 2 * SOL).unwrap();
    let swapped = witness_documents(&setup, Transfer::Overdrawn, SOL).unwrap();
    assert_eq!(honest.intent.len(), swapped.intent.len());

    let documents = vote_documents(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    let mut plan =
        prepare_for_voter(&setup, &documents, &[honest.as_witness(spec_address(&setup.vault))], &[]).unwrap();
    let id = |intent: &[u8]| *Intent::parse(intent).unwrap().implementation();
    let [honest_id, swapped_id] = [id(&honest.intent), id(&swapped.intent)];
    let renamed = [
        (
            index_address(DocumentKind::Implementation, &honest_id),
            index_address(DocumentKind::Implementation, &swapped_id),
        ),
        (
            version_address(DocumentKind::Implementation, &honest_id),
            version_address(DocumentKind::Implementation, &swapped_id),
        ),
    ];

    for instruction in &mut plan.transaction.instructions {
        replace_all(&mut instruction.data, &honest.intent, &swapped.intent);

        for meta in &mut instruction.accounts {
            if let Some((_, to)) = renamed.iter().find(|(from, _)| *from == Some(meta.address)) {
                meta.address = to.unwrap();
            }
        }
    }

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(registry::RegistryError::WitnessDiffers) && failed_in(&failed, &registry::ID), "{failed}");
}

/// The vault that runs an execute, and the vault whose suffix the owner signs.
#[derive(Clone, Copy)]
struct Vaults {
    run: u8,
    signed: u8,
}

const VAULT_0: Vaults = Vaults { run: 0, signed: 0 };

/// A bunker's relayed execute that `relayer` pays, whose check is built with `pda` as the signer
/// that needs no key. The owner signs the text.
fn relayed_execute(
    setup: &Setup,
    owner: &Keypair,
    plan: &Plan,
    pda: &SpecAddress,
    vaults: Vaults,
) -> Result<Instruction, Failure> {
    let intent = plan.intents.first().ok_or_else(|| failure("the plan holds no intent".to_owned()))?;
    let owner_address = spec_address(&owner.pubkey());
    let bunker = bunker_addresses(&owner_address)?.bunker();
    let addresses = BunkerAddresses::of(bunker, vaults.run).map_err(failure)?;
    let extra: Vec<SpecAddress> = intent.message_accounts.iter().chain(&intent.input_accounts).copied().collect();
    let check = CheckCall::from_plan(plan, &extra, pda).map_err(failure)?;

    let bunker = setup.svm.get_account(&solana(&addresses.bunker())).map(|account| account.data).unwrap_or_default();
    let nonces = bunker_call::nonces(&bunker).ok_or_else(|| failure("the bunker holds no nonces".to_owned()))?;
    let nonce = nonces.lane_nonce(bunker_call::Lane::L0);
    let clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    let now = u64::try_from(clock.unix_timestamp).map_err(|error| failure(error.to_string()))?;
    let maximum = bunker_call::MessageAge::DEFAULT;
    let issued_at = now.max(check.expires_at.saturating_sub(u64::from(maximum.seconds())));
    let window =
        MessageWindow::new(issued_at, check.expires_at, now, maximum).map_err(|error| failure(format!("{error:?}")))?;
    let keys: Vec<_> = check.accounts.iter().map(|meta| meta.address).collect();
    let suffix = bunker_message_suffix("mainnet", vaults.signed, &nonce, window, None, None);
    let text = format!("{}{suffix}", intent.text);
    let signature: [u8; 64] = owner.sign_message(text.as_bytes()).into();

    let invocation =
        sdp_intents_bunker_wire::compact(&check.data, &keys).map_err(|error| failure(format!("{error:?}")))?;
    let invocation_len = u32::try_from(invocation.len()).map_err(|error| failure(error.to_string()))?;
    let data = [
        &instruction_discriminator("execute")[..],
        &[addresses.vault_index()],
        &[0],
        &invocation_len.to_le_bytes(),
        &invocation,
        &issued_at.to_le_bytes(),
        &[0],
        &nonce.value,
        &bunker_call::TextSignature::ed25519_text(&signature).execute_tail().map_err(failure)?,
    ]
    .concat();
    let fixed = [
        AccountMeta { address: addresses.bunker(), role: AccountRole::Writable },
        AccountMeta { address: addresses.vault(), role: AccountRole::Writable },
        AccountMeta { address: sdp_intents_planner::REGISTRY_PROGRAM, role: AccountRole::Readonly },
        AccountMeta { address: bunker_call::BUNKER_PROGRAM, role: AccountRole::Readonly },
        AccountMeta { address: bunker_call::BUNKER_PROGRAM, role: AccountRole::Readonly },
        AccountMeta { address: sdp_intents_bunker_text::BUNKER_PAUSE, role: AccountRole::Readonly },
    ];

    Ok(Instruction {
        program: bunker_call::BUNKER_PROGRAM,
        accounts: fixed.into_iter().chain(check.accounts.iter().cloned()).collect(),
        data,
    })
}

/// Whether the relayer's own reading of the transaction refuses `execute`, and the bunker refuses
/// it when it is sent anyway. The relayer loses no more than the network fee.
fn relay_refused(setup: &mut Setup, relayer: &Keypair, execute: Instruction) -> bool {
    let misplaced = misplaced_fee_payer(&execute, &spec_address(&relayer.pubkey())).is_some();
    let before = lamports(&setup.svm, &relayer.pubkey());
    let sent = send(&mut setup.svm, relayer, &[execute], &[relayer]);
    let refused =
        sent.is_err_and(|failed| failed.is(anchor_lang::Error::Custom(u32::from(bunker::InnerError::SignerNotNew))));

    misplaced && refused && before.saturating_sub(lamports(&setup.svm, &relayer.pubkey())) <= 10_000
}

/// The owner signs a SOL transfer from the relayer's fee payer to a thief. The relayer signs the
/// transaction as its fee payer, and its signature would reach the transfer.
#[test]
fn a_relayed_intent_spends_the_relayers_lamports() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let relayer_address = relayer.pubkey();
    let thief = Address::new_unique();
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/system.token.transfer@^1",
             "inputs": {{ "from": "{relayer_address}", "to": "{thief}", "mint": "11111111111111111111111111111111", "amount": "{}" }} }}"#,
        SOL.div_euclid(2)
    );
    let documents = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SYSTEM_TRANSFER,
        &intent,
        &relayer_address,
    )
    .unwrap();
    let plan = prepare_for_voter(&setup, &documents, &[], &[]).unwrap();

    let execute = relayed_execute(&setup, &owner, &plan, &spec_address(&relayer_address), VAULT_0).unwrap();
    assert!(relay_refused(&mut setup, &relayer, execute));
    assert_eq!(lamports(&setup.svm, &thief), 0);
}

/// The owner signs a token transfer from the vault to a new recipient, with the relayer as the rent
/// payer, so the relayer's signature would fund the recipient's token account.
#[test]
fn a_relayed_intent_makes_the_relayer_pay_its_rent() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    let (mint, recipient) = (Address::new_unique(), Address::new_unique());
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &associated_token_account(&vault, &mint), &mint, &vault, 1_000).unwrap();
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/splToken.transfer@^1",
             "inputs": {{ "from": "{vault}", "to": "{recipient}", "mint": "{mint}", "amount": "10" }} }}"#
    );
    let documents = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SPL_TOKEN_TRANSFER,
        &intent,
        &relayer.pubkey(),
    )
    .unwrap();
    let plan = prepare_for_voter(&setup, &documents, &[], &[]).unwrap();

    let execute = relayed_execute(&setup, &owner, &plan, &spec_address(&vault), VAULT_0).unwrap();
    assert!(relay_refused(&mut setup, &relayer, execute));
    assert!(setup.svm.get_account(&associated_token_account(&recipient, &mint)).is_none());
}

/// A token transfer from the vault to `to`, whose token account exists, as a proposal's stated
/// intent or as a vote's witness.
fn token_transfer_inputs(setup: &mut Setup) -> Result<String, Failure> {
    let (vault, to, mint) = (setup.vault, setup.to, Address::new_unique());
    set_mint(&mut setup.svm, &mint, 6)?;
    set_token_account(&mut setup.svm, &associated_token_account(&vault, &mint), &mint, &vault, 1_000)?;
    set_token_account(&mut setup.svm, &associated_token_account(&to, &mint), &mint, &to, 0)?;

    Ok(format!(r#"{{ "from": "{vault}", "to": "{to}", "mint": "{mint}", "amount": "10" }}"#))
}

/// A member stores a proposed token transfer with the recipient's wallet made writable in the
/// message, which the transfer names readonly, so Squads runs the transfer with it writable. The
/// vote binds the message's roles, so no witness matches it, and the registry guards the raised
/// write, which the stored check's guarded accounts leave out.
#[test]
fn a_stored_message_raises_a_write_that_no_check_states() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let inputs = token_transfer_inputs(&mut setup).unwrap();
    let transaction = stated_text("token.transfer", "splToken.transfer", &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report).unwrap();
    catalog.compile_implementation(definitions::SPL_TOKEN_TRANSFER).map_err(report).unwrap();
    let plan = propose(&setup, catalog, &transaction, &member.pubkey(), &[], &ProposalOptions::default()).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    let honest = Compact::of_plan(&plan).unwrap();

    let index = NEXT_INDEX + 1;
    let mut raised = honest.at_index(index, &setup).unwrap();
    let to = spec_address(&setup.to);
    let key = raised.keys.iter_mut().find(|key| key.address == to).unwrap();
    assert_eq!(key.role, AccountRole::Readonly);
    key.role = AccountRole::Writable;
    store_and_approve(&mut setup, index, &raised).unwrap();

    let witness = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/splToken.transfer@^1", "inputs": {inputs} }}"#
    );
    let witness = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SPL_TOKEN_TRANSFER,
        &witness,
        &setup.vault,
    )
    .unwrap();
    let documents = vote_documents(&setup, Vote::Execute, index, &member.pubkey()).unwrap();
    let vote = prepare_for_voter(&setup, &documents, &[witness.as_witness(spec_address(&setup.vault))], &[]);
    assert!(vote.is_err_and(|failed| failed.to_string().contains("WitnessDiffers")));

    let failed = execute_directly(&mut setup, index, &raised, &member).unwrap_err();
    assert!(failed.is(registry::RegistryError::WrongGuardedAccounts) && failed_in(&failed, &registry::ID), "{failed}");
}

/// The suffix names the vault's index, and implies vault 0. A text signed for vault 0 does not run
/// from vault 1, and a text signed for vault 1 does not run from vault 0. Each intent is a transfer
/// from the vault that runs it, so only the suffix differs.
#[test]
fn a_text_signed_for_one_vault_is_refused_from_another() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let bunker = bunker_addresses(&spec_address(&owner.pubkey())).unwrap().bunker();
    let to = Address::new_unique();
    let payer = relayer.pubkey();
    let amount = SOL.div_euclid(10);
    let transfer_from = |setup: &mut Setup, vaults: Vaults| {
        let vault = solana(&BunkerAddresses::of(bunker, vaults.run).unwrap().vault());
        setup.svm.airdrop(&vault, SOL).unwrap();
        let intent = format!(
            r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
                 "implementation": "chewing.glass/system.token.transfer@^1",
                 "inputs": {{ "from": "{vault}", "to": "{to}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }} }}"#
        );
        let documents =
            compile(&setup.organization, definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, &intent, &payer)
                .unwrap();
        let plan = prepare_for_voter(setup, &documents, &[], &[]).unwrap();

        relayed_execute(setup, &owner, &plan, &spec_address(&vault), vaults).unwrap()
    };

    for vaults in [Vaults { run: 1, signed: 0 }, Vaults { run: 0, signed: 1 }] {
        let execute = transfer_from(&mut setup, vaults);
        let refused = send(&mut setup.svm, &relayer, &[execute], &[&relayer]).unwrap_err();
        assert!(refused.is(bunker::BunkerError::WrongSignature), "{refused}");
    }

    assert_eq!(lamports(&setup.svm, &to), 0);
    let execute = transfer_from(&mut setup, Vaults { run: 1, signed: 1 });
    send(&mut setup.svm, &relayer, &[execute], &[&relayer]).unwrap();
    assert_eq!(lamports(&setup.svm, &to), amount);
}
