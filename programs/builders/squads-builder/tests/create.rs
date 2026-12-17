//! `squads.v4.create` against the mainnet Squads v4 program: the builder's instruction creates the
//! multisig at the address that it outputs, with the members and the threshold of the request.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use intents_spec::Address;
use intents_squads as squads;

use common::{send, spec, squad, staged_build};

/// `build_create_v1` of the squads builder.
const BUILD_CREATE: [u8; 8] = [0xa8, 0x6d, 0x19, 0xd8, 0xf8, 0x71, 0xf0, 0xcf];
/// The multisig's threshold u16 and its member count u32 follow the discriminator, the create key
/// and the config authority (`Multisig` in Squads v4).
const THRESHOLD_OFFSET: usize = 8 + 32 + 32;

fn create_data(members: &[Address], threshold: u16) -> Vec<u8> {
    let count = u32::try_from(members.len()).unwrap_or(u32::MAX).to_le_bytes();
    let listed: Vec<u8> = members.iter().flat_map(|member| member.0).collect();

    // `{builder.bumps}` holds only the signing count, and the call passes no signing account.
    [&BUILD_CREATE[..], &count, &listed, &threshold.to_le_bytes(), &1u32.to_le_bytes(), &[0]].concat()
}

#[test]
fn the_creator_makes_a_two_of_three_multisig_at_the_create_key() {
    let mut squad = squad(3).unwrap();
    let creator = squad.members.remove(0);
    let create_key = Keypair::new();
    let members: Vec<Address> =
        [&creator].into_iter().chain(&squad.members).map(|member| spec(&member.pubkey())).collect();
    let accounts = [spec(&creator.pubkey()), squads::program_config_address().unwrap(), spec(&create_key.pubkey())];

    let built = staged_build(&mut squad.svm, &create_data(&members, 2), &accounts, &spec(&creator.pubkey())).unwrap();
    send(&mut squad.svm, &creator, &built, &[&creator, &create_key]).unwrap();

    let multisig = squads::multisig_address(&spec(&create_key.pubkey())).unwrap();
    let data = squad.svm.get_account(&common::solana(&multisig)).unwrap().data;
    let threshold = &data[THRESHOLD_OFFSET..THRESHOLD_OFFSET + 2];
    assert_eq!(threshold, &2u16.to_le_bytes()[..]);
    assert!(members.iter().all(|member| data.windows(32).any(|window| window == member.0)));
}

#[test]
fn a_threshold_above_the_member_count_is_refused_before_squads_runs() {
    let mut squad = squad(1).unwrap();
    let creator = squad.members.remove(0);
    let create_key = Keypair::new();
    let accounts = [spec(&creator.pubkey()), squads::program_config_address().unwrap(), spec(&create_key.pubkey())];

    let refused =
        staged_build(&mut squad.svm, &create_data(&[spec(&creator.pubkey())], 2), &accounts, &spec(&creator.pubkey()));

    assert_eq!(refused, Err("badMembers".to_owned()));
}
