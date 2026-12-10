//! The lamports that the System instructions of a landed transaction take from one account, as a
//! relayer such as Kora counts them: each transfer and create that the account funds, at the top
//! level and by CPI. A return of lamports in the same transaction does not count.

use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::Message;

use sdp_intents_message::solana_address;
use sdp_intents_planner::Transaction;
use sdp_intents_spec::Address;

use crate::convert::instructions;

const SYSTEM_PROGRAM: Address = Address([0; 32]);
const CREATE_ACCOUNT: u32 = 0;
const TRANSFER: u32 = 2;
const CREATE_ACCOUNT_WITH_SEED: u32 = 3;
const CREATE_ACCOUNT_ALLOW_PREFUND: u32 = 13;

/// The lamports that `transaction`'s System instructions moved out of `funder`, as `landed` ran it.
/// `landed` is what `send_transaction` returned for `transaction`, so that its account indexes
/// resolve against the same keys.
pub fn system_outflow(
    transaction: &Transaction,
    landed: &TransactionMetadata,
    funder: &Address,
) -> Result<u64, String> {
    let message = Message::new(&instructions(transaction), Some(&solana_address(transaction.fee_payer)));
    let keys: Vec<Address> = message.account_keys.iter().map(|key| Address(key.to_bytes())).collect();
    let key = |index: u8| keys.get(usize::from(index)).copied().ok_or("an instruction names no account key");
    let top_level = message
        .instructions
        .iter()
        .map(|instruction| (instruction.program_id_index, &instruction.accounts, &instruction.data));
    let inner = landed.inner_instructions.iter().flatten().map(|inner| {
        let instruction = &inner.instruction;

        (instruction.program_id_index, &instruction.accounts, &instruction.data)
    });

    top_level.chain(inner).try_fold(0u64, |total, (program, accounts, data)| {
        if key(program)? != SYSTEM_PROGRAM {
            return Ok(total);
        }

        let accounts = accounts.iter().map(|index| key(*index)).collect::<Result<Vec<_>, _>>()?;
        let funded = system_funding(&accounts, data)?.filter(|funding| funding.source == *funder);

        total
            .checked_add(funded.map_or(0, |funding| funding.lamports))
            .ok_or_else(|| "the outflow overflows".to_owned())
    })
}

struct SystemFunding {
    source: Address,
    lamports: u64,
}

/// The account that a System instruction debits and the lamports it moves, or `None` for one that
/// moves no lamports out of a funder.
fn system_funding(accounts: &[Address], data: &[u8]) -> Result<Option<SystemFunding>, String> {
    let (tag, rest) = data.split_first_chunk::<4>().ok_or("a System instruction has no tag")?;
    let lamports_at = |offset: usize| {
        rest.get(offset..)
            .and_then(|bytes| bytes.first_chunk::<8>())
            .map(|bytes| u64::from_le_bytes(*bytes))
            .ok_or_else(|| "a System instruction has no lamports".to_owned())
    };
    let account =
        |at: usize| accounts.get(at).copied().ok_or_else(|| "a System instruction has too few accounts".to_owned());

    match u32::from_le_bytes(*tag) {
        CREATE_ACCOUNT | TRANSFER => Ok(Some(SystemFunding { source: account(0)?, lamports: lamports_at(0)? })),
        CREATE_ACCOUNT_WITH_SEED => {
            let seed_len = lamports_at(32)?;
            let seed_end = usize::try_from(seed_len).ok().and_then(|len| len.checked_add(40)).ok_or("a long seed")?;

            Ok(Some(SystemFunding { source: account(0)?, lamports: lamports_at(seed_end)? }))
        }
        CREATE_ACCOUNT_ALLOW_PREFUND => match lamports_at(0)? {
            0 => Ok(None),
            lamports => Ok(Some(SystemFunding { source: account(1)?, lamports })),
        },
        _ => Ok(None),
    }
}
