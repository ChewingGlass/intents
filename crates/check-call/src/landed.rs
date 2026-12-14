//! Reads portable intents from the first argument of registry instructions. A transaction that
//! landed before `begin_intent` holds the registry's legacy calls
//! (`sdp_intents_planner::LEGACY_REGISTRY_CALLS`), which hold the intent at the same place.

use sdp_intents_planner::{LEGACY_REGISTRY_CALLS, REGISTRY_PROGRAM};
use sdp_intents_spec::Address;

use sdp_intents_registry_client::instruction_discriminator;

const REGISTRY_CALLS: [&str; 2] = ["begin_intent", "begin_inner_intent"];

/// One top-level instruction: the program that it calls, and its data.
#[derive(Clone, Copy, Debug)]
pub struct ProgramCall<'a> {
    pub program: Address,
    pub data: &'a [u8],
}

/// The portable intent of each registry call, in instruction order.
pub fn called_intents<'a>(calls: &[ProgramCall<'a>]) -> Vec<&'a [u8]> {
    calls
        .iter()
        .filter_map(|call| match call.program {
            REGISTRY_PROGRAM => registry_intent(call.data),
            _ => None,
        })
        .collect()
}

fn registry_intent(data: &[u8]) -> Option<&[u8]> {
    let mut names = REGISTRY_CALLS.iter().chain(&LEGACY_REGISTRY_CALLS);
    let named = names.any(|name| data.starts_with(&instruction_discriminator(name)));

    named.then(|| first_argument(data)).flatten()
}

/// The `Vec<u8>` after the 8-byte discriminator.
fn first_argument(data: &[u8]) -> Option<&[u8]> {
    let (len, rest) = data.get(8..)?.split_first_chunk::<4>()?;
    let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;

    rest.get(..len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_registry_client::borsh_bytes;

    fn call(name: &str, argument: &[u8]) -> Vec<u8> {
        [&instruction_discriminator(name)[..], &borsh_bytes(argument).unwrap(), &[9, 9]].concat()
    }

    #[test]
    fn reads_top_level_registry_calls() {
        let begin = call("begin_intent", b"first");
        let inner = call("begin_inner_intent", b"second");
        let other = call("end_intent", b"no");
        let calls = [
            ProgramCall { program: REGISTRY_PROGRAM, data: &begin },
            ProgramCall { program: REGISTRY_PROGRAM, data: &other },
            ProgramCall { program: REGISTRY_PROGRAM, data: &inner },
            ProgramCall { program: Address([3; 32]), data: &begin },
        ];

        assert_eq!(called_intents(&calls), [&b"first"[..], &b"second"[..]]);
    }

    #[test]
    fn skips_a_call_whose_argument_is_short() {
        let mut begin = call("begin_intent", b"first");
        begin.truncate(14);

        assert!(called_intents(&[ProgramCall { program: REGISTRY_PROGRAM, data: &begin }]).is_empty());
    }

    #[test]
    fn reads_the_legacy_calls_of_landed_transactions() {
        let data = call("authorize_intent", b"authorized intent");
        let digest = call("check_intent_digest", b"checked intent");
        let calls = [
            ProgramCall { program: REGISTRY_PROGRAM, data: &data },
            ProgramCall { program: REGISTRY_PROGRAM, data: &digest },
        ];

        assert_eq!(called_intents(&calls), [b"authorized intent".as_slice(), b"checked intent".as_slice()]);
    }
}
