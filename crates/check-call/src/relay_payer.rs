//! Where a relayed instruction may name the transaction's fee payer. A relayer's key signs the
//! whole transaction, so it signs or pays only where the relay program takes a payer. The Kora
//! gateway, a relayer's wallet and the verifier module all read a relay with this module
//! (`intents_client::relay::Relay`). [`PAYER_SLOTS`] states each program's payer slots, and
//! `programs/private-earn/tests/payer_slots.rs` fails when a program's `Accounts` struct disagrees.
//! Onchain, `intents-inner-intent` keeps an outer signer out of each intent's span.

use intents_planner::{Budget, Instruction, Transaction};
use intents_registry_client::instruction_discriminator;
use intents_spec::vector_flow::BEGIN_FLOW_STEP;
use intents_spec::Address;

/// The first account of a relay instruction that names `fee_payer` as a signer or writable where the
/// program takes no payer.
pub fn misplaced_fee_payer(instruction: &Instruction, fee_payer: &Address) -> Option<usize> {
    let slots = payer_slots(instruction);

    instruction.accounts.iter().enumerate().find_map(|(at, meta)| {
        let uses = meta.address == *fee_payer && (meta.role.signer() || meta.role.writable());

        (uses && !slots.contains(&at)).then_some(at)
    })
}

/// Where an instruction takes the transaction's payer, as its program declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayerSlot {
    /// The declared account at this position: a `mut` `Signer` of the instruction's `Accounts`.
    Declared(usize),
    /// The ring's payer, the first of the pool's accounts, which follow `declared` accounts.
    PoolPayer { declared: usize },
    /// The fee payer of `begin_inner_intent`, after `declared` accounts and the pool's accounts.
    /// The args hold the count of the pool's accounts right after the discriminator.
    CheckPayer { declared: usize },
}

/// The payer slots of one relay instruction, by its program and its Anchor name.
pub struct PayerSlots {
    pub program: Address,
    pub instruction: &'static str,
    pub slots: &'static [PayerSlot],
}

/// Every relay instruction that takes the payer. An instruction of [`RELAY_SHAPES`] that this table
/// does not name takes the payer nowhere.
pub const PAYER_SLOTS: [PayerSlots; 5] = [
    PayerSlots { program: PRIVATE_EARN, instruction: "register", slots: &[PayerSlot::Declared(0)] },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "shield_private",
        slots: &[PayerSlot::PoolPayer { declared: SHIELD_PRIVATE_DECLARED }],
    },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "transfer_private",
        slots: &[PayerSlot::PoolPayer { declared: TRANSFER_PRIVATE_DECLARED }],
    },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "execute",
        slots: &[
            PayerSlot::PoolPayer { declared: EXECUTE_DECLARED },
            PayerSlot::CheckPayer { declared: EXECUTE_DECLARED },
        ],
    },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "execute_private",
        slots: &[
            PayerSlot::PoolPayer { declared: EXECUTE_PRIVATE_DECLARED },
            PayerSlot::CheckPayer { declared: EXECUTE_PRIVATE_DECLARED },
        ],
    },
];

impl PayerSlot {
    /// The account's position in `instruction`, or `None` for args without the pool's count.
    fn position(self, instruction: &Instruction) -> Option<usize> {
        match self {
            Self::Declared(at) => Some(at),
            Self::PoolPayer { declared } => Some(declared),
            Self::CheckPayer { declared } => {
                let pool_accounts = instruction.data.get(8).copied().map(usize::from)?;

                declared.checked_add(pool_accounts)
            }
        }
    }
}

/// The accounts where a relay program takes the transaction's payer.
fn payer_slots(instruction: &Instruction) -> Vec<usize> {
    let discriminator = |name: &str| instruction.data.starts_with(&instruction_discriminator(name));

    PAYER_SLOTS
        .iter()
        .find(|entry| entry.program == instruction.program && discriminator(entry.instruction))
        .map_or_else(Vec::new, |entry| entry.slots.iter().filter_map(|slot| slot.position(instruction)).collect())
}

/// The depositor of a ring `shield_private`, or `None` for another instruction.
pub fn shield_depositor(instruction: &Instruction) -> Option<Address> {
    let shield = instruction.program == PRIVATE_EARN
        && instruction.data.starts_with(&instruction_discriminator("shield_private"));
    let at = instruction.accounts.len().checked_sub(SHIELD_DEPOSITOR_FROM_END)?;

    shield.then(|| instruction.accounts.get(at)).flatten().filter(|meta| meta.role.signer()).map(|meta| meta.address)
}

/// A transaction shape that a relayer's gateway admits: one relay instruction for each step, in
/// order, and each step names the instructions that it accepts. ComputeBudget instructions may
/// stand anywhere. The gateway (`intents_client::relay::Relay`) and the registry's test of
/// each shape's lamports both read [`RELAY_SHAPES`].
pub struct RelayShape {
    pub program: Address,
    pub steps: &'static [&'static [&'static str]],
}

pub const RELAY_SHAPES: [RelayShape; 1] = [RelayShape {
    program: PRIVATE_EARN,
    steps: &[&["register", "shield_private", "transfer_private", "execute", "execute_private"]],
}];

impl RelayShape {
    /// Whether `instructions`, without their ComputeBudget instructions, are this shape.
    pub fn admits(&self, instructions: &[&Instruction]) -> bool {
        instructions.len() == self.steps.len()
            && instructions.iter().zip(self.steps).all(|(instruction, names)| {
                instruction.program == self.program
                    && names.iter().any(|name| instruction.data.starts_with(&instruction_discriminator(name)))
            })
    }
}

/// The declared accounts of the ring program's instructions that take the pool's accounts after
/// them.
pub const EXECUTE_DECLARED: usize = 3;
pub const EXECUTE_PRIVATE_DECLARED: usize = 6;
pub const SHIELD_PRIVATE_DECLARED: usize = 4;
/// `shield_private`'s depositor, which co-signs it, is this many accounts before the end: the
/// authority of the deposit leg, as the ring program reads it (`ShieldDepositor::from_leg`).
pub const SHIELD_DEPOSITOR_FROM_END: usize = 3;
pub const TRANSFER_PRIVATE_DECLARED: usize = 5;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
pub const PRIVATE_EARN: Address = intents_bunker_text::PRIVATE_EARN_PROGRAM;

/// The most compute units that a relayed Vector transaction may request. A relayed SOL send uses
/// about 113,000 units, and a Squads execute by a Vector member about 287,000. A two-leg Kamino
/// withdrawal uses 405,000 without the Vector calls. The bound holds each of them with a margin.
pub const RELAY_COMPUTE_UNIT_LIMIT: u32 = 600_000;

/// The budget of a relayed Vector transaction. A builder that `begin_intent` runs by CPI can need
/// the largest heap. A v1 transaction that sets no loaded accounts limit can load no account, so
/// the relay sets the largest.
pub const RELAY_BUDGET: Budget = Budget {
    compute_unit_limit: RELAY_COMPUTE_UNIT_LIMIT,
    loaded_accounts_data_size_limit: Budget::MAXIMUM.loaded_accounts_data_size_limit,
    heap_size: Budget::MAXIMUM.heap_size,
};

/// Refuses a budget that charges the relayer a priority fee or requests more than [`RELAY_BUDGET`].
pub fn check_relay_budget(transaction: &Transaction) -> Result<(), &'static str> {
    let Budget { compute_unit_limit, loaded_accounts_data_size_limit, heap_size } = transaction.budget;
    if transaction.priority_fee_lamports != 0 {
        return Err("a Vector relay pays no priority fee");
    }

    if compute_unit_limit == 0 {
        return Err("a Vector relay sets a compute unit limit");
    }

    if compute_unit_limit > RELAY_BUDGET.compute_unit_limit {
        return Err("the Vector relay compute unit limit exceeds its bound");
    }

    if loaded_accounts_data_size_limit != RELAY_BUDGET.loaded_accounts_data_size_limit {
        return Err("a Vector relay requests the largest loaded accounts data limit");
    }

    if heap_size > RELAY_BUDGET.heap_size {
        return Err("the Vector relay heap exceeds its bound");
    }

    Ok(())
}

/// Returns the SOL fee of a Vector relay transaction with no payer access inside its spans.
/// A flow pays the fee once, in the `Passthrough` of its last step. A cancel's `Passthrough` holds
/// only the payment, and the verifier admits that shape only for a cancel. `transaction` is a decoded
/// message, so its budget holds what its ComputeBudget instructions or its v1 header request.
pub fn vector_fee(
    transaction: &Transaction,
    programs: crate::vector::VectorPrograms,
    payer: &Address,
) -> Result<u64, &'static str> {
    check_relay_budget(transaction)?;

    let calls = transaction.instructions.iter().filter(|ix| !ix.is_budget()).collect::<Vec<_>>();
    let [verify, advance, first, staged @ ..] = calls.as_slice() else { return Err("wrong Vector relay shape") };
    if ![programs.ed25519, programs.mldsa44].contains(&verify.program)
        || !verify.data.starts_with(&[0])
        || advance.program != programs.core
        || !advance.data.starts_with(&[0])
        || first.program != programs.core
    {
        return Err("wrong Vector relay programs");
    }

    let vector = verify.accounts.first().ok_or("missing Vector signer")?.address;
    if advance.accounts.first().map(|meta| meta.address) != Some(vector) {
        return Err("the Vector signer changed");
    }

    let steps = staged
        .chunks(2)
        .map(|pair| match pair {
            [begin, passthrough]
                if begin.program == verify.program
                    && begin.data.first() == Some(&BEGIN_FLOW_STEP)
                    && passthrough.program == programs.core =>
            {
                Ok(*passthrough)
            }
            [_, _] => Err("wrong Vector relay flow step"),
            _ => Err("wrong Vector relay shape"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let wallet = intents_registry_client::find_program_address(&[&vector.0], &programs.core)
        .map_err(|_| "invalid Vector system wallet")?;
    let span = SpanOf { vector, wallet, payer };
    if staged.is_empty() && first.data.get(..4) == Some(&CANCEL_PASSTHROUGH[..]) {
        return span.cancel_fee(first);
    }

    let (last, unpaid) = steps.split_last().map_or((*first, Vec::new()), |(last, rest)| {
        (*last, core::iter::once(*first).chain(rest.iter().copied()).collect())
    });

    for passthrough in unpaid {
        span.check(passthrough, false)?;
    }

    span.check(last, true)?.ok_or("missing Vector relay payment")
}

/// The wallet that a relayed `Passthrough` signs as, and the payer that it must not name.
struct SpanOf<'a> {
    vector: Address,
    wallet: Address,
    payer: &'a Address,
}

/// A `Passthrough` that signs as the system wallet and makes one call.
const CANCEL_PASSTHROUGH: [u8; 4] = [1, 1, 1, 1];

impl SpanOf<'_> {
    /// Reads the `Passthrough` of a relayed cancel: one payment and nothing else.
    fn cancel_fee(&self, passthrough: &Instruction) -> Result<u64, &'static str> {
        let bytes = passthrough.data.get(CANCEL_PASSTHROUGH.len()..).ok_or("wrong Vector relay cancel")?;
        let [_, signer, accounts @ ..] = passthrough.accounts.as_slice() else {
            return Err("missing Passthrough signer");
        };
        if signer.address != self.vector {
            return Err("the Vector signer changed");
        }

        let mut cursor = intents_spec::cursor::ByteCursor::new(bytes, "truncated Passthrough");
        let mut accounts = accounts;
        let fee = next_vector_call(&mut cursor, &mut accounts)?;
        if !cursor.rest().is_empty() || !accounts.is_empty() {
            return Err("wrong Vector relay cancel");
        }

        self.fee_amount(&fee)
    }

    /// Reads one `Passthrough`: its span, its `end_intent` and, when `pays_fee`, the payment that
    /// follows. Returns the payment's amount.
    fn check(&self, passthrough: &Instruction, pays_fee: bool) -> Result<Option<u64>, &'static str> {
        let payer = self.payer;
        let [1, 1, 1, count, bytes @ ..] = passthrough.data.as_slice() else { return Err("wrong Vector signing mode") };
        let [_, signer, accounts @ ..] = passthrough.accounts.as_slice() else {
            return Err("missing Passthrough signer");
        };
        if signer.address != self.vector {
            return Err("the Vector signer changed");
        }

        let tail = count
            .checked_sub(if pays_fee { 2 } else { 1 })
            .filter(|count| *count > 0)
            .ok_or("missing Vector relay tail")?;
        let mut cursor = intents_spec::cursor::ByteCursor::new(bytes, "truncated Passthrough");
        let mut accounts = accounts;
        for _ in 0..tail {
            let call = next_vector_call(&mut cursor, &mut accounts)?;
            if call.program == *payer || call.accounts.iter().any(|meta| meta.address == *payer) {
                return Err("the relay payer appears inside the primary span");
            }
        }

        let end = next_vector_call(&mut cursor, &mut accounts)?;
        let fee = pays_fee.then(|| next_vector_call(&mut cursor, &mut accounts)).transpose()?;
        if end.program != intents_spec::REGISTRY_PROGRAM
            || end.data != intents_spec::END_INTENT
            || end.accounts.first().map(|meta| meta.address) != Some(*payer)
            || end.accounts.iter().skip(1).any(|meta| meta.address == *payer)
            || !cursor.rest().is_empty()
            || !accounts.is_empty()
        {
            return Err("wrong Vector relay finalizer");
        }

        fee.map(|fee| self.fee_amount(&fee)).transpose()
    }

    fn fee_amount(&self, fee: &VectorRelayCall<'_>) -> Result<u64, &'static str> {
        let [from, to] = fee.accounts else { return Err("wrong Vector relay fee accounts") };
        let Some(remaining) = fee.data.strip_prefix(&crate::vector::TRANSFER) else {
            return Err("wrong Vector relay payment instruction");
        };
        if fee.program != SYSTEM_PROGRAM
            || from.address != self.wallet
            || to.address != *self.payer
            || !from.role.writable()
            || !to.role.writable()
        {
            return Err("wrong Vector relay payment");
        }

        remaining.try_into().map(u64::from_le_bytes).map_err(|_| "wrong Vector relay amount")
    }
}

struct VectorRelayCall<'a> {
    program: Address,
    accounts: &'a [intents_planner::AccountMeta],
    data: &'a [u8],
}

fn next_vector_call<'a>(
    cursor: &mut intents_spec::cursor::ByteCursor<'a, &'static str>,
    remaining: &mut &'a [intents_planner::AccountMeta],
) -> Result<VectorRelayCall<'a>, &'static str> {
    let count = usize::from(cursor.byte()?);
    let len = usize::from(cursor.u16()?);
    let data = cursor.take(len)?;
    let (program, accounts) = remaining.split_first().ok_or("missing Passthrough program")?;
    let (accounts, rest) = accounts.split_at_checked(count).ok_or("missing Passthrough accounts")?;
    *remaining = rest;

    Ok(VectorRelayCall { program: program.address, accounts, data })
}

#[cfg(test)]
mod tests {
    use intents_planner::AccountMeta;
    use intents_spec::AccountRole;

    use super::*;

    /// A ring instruction of `accounts` accounts, with the payer as a writable signer at `payer_at`
    /// and a pool of `pool_accounts` accounts in its args.
    fn ring_instruction(name: &str, pool_accounts: u8, accounts: usize, payer_at: usize) -> Instruction {
        let payer = Address([9; 32]);
        let account = |at: usize| match at == payer_at {
            true => AccountMeta { address: payer, role: AccountRole::WritableSigner },
            false => AccountMeta { address: Address([1; 32]), role: AccountRole::Writable },
        };

        Instruction {
            program: PRIVATE_EARN,
            accounts: (0..accounts).map(account).collect(),
            data: [&instruction_discriminator(name)[..], &[pool_accounts], &[0; 8]].concat(),
        }
    }

    /// Each ring instruction takes the payer at its slots and refuses it at every other account.
    #[test]
    fn each_ring_instruction_takes_the_payer_only_at_its_slots() {
        let pool = 3;
        let cases: [(&str, usize, &[usize]); 5] = [
            ("register", 4, &[0]),
            ("shield_private", SHIELD_PRIVATE_DECLARED + 5, &[SHIELD_PRIVATE_DECLARED]),
            ("transfer_private", TRANSFER_PRIVATE_DECLARED + 5, &[TRANSFER_PRIVATE_DECLARED]),
            ("execute", EXECUTE_DECLARED + 6, &[EXECUTE_DECLARED, EXECUTE_DECLARED + 3]),
            (
                "execute_private",
                EXECUTE_PRIVATE_DECLARED + 6,
                &[EXECUTE_PRIVATE_DECLARED, EXECUTE_PRIVATE_DECLARED + 3],
            ),
        ];

        for (name, accounts, slots) in cases {
            for at in 0..accounts {
                let misplaced = misplaced_fee_payer(&ring_instruction(name, pool, accounts, at), &Address([9; 32]));
                let expected = (!slots.contains(&at)).then_some(at);

                assert_eq!(misplaced, expected, "{name} with the payer at {at}");
            }
        }
    }

    /// A ring instruction that the table does not name, such as `init_users`, takes the payer nowhere.
    #[test]
    fn an_unlisted_ring_instruction_takes_no_payer() {
        let instruction = ring_instruction("init_users", 0, 3, 0);

        assert_eq!(misplaced_fee_payer(&instruction, &Address([9; 32])), Some(0));
    }

    const PAYER: Address = Address([9; 32]);

    fn relay() -> crate::relay_fixture::RelayFixture {
        crate::relay_fixture::RelayFixture::new(PAYER, 5_000)
    }

    fn fee_of(transaction: &Transaction) -> Result<u64, &'static str> {
        vector_fee(transaction, relay().programs, &PAYER)
    }

    #[test]
    fn a_relay_with_a_bounded_budget_and_no_priority_fee_pays_its_fee() {
        let mut transaction = relay().transaction().unwrap();
        assert_eq!(fee_of(&transaction), Ok(5_000));

        transaction.budget = Budget { compute_unit_limit: 1, heap_size: 0, ..RELAY_BUDGET };
        assert_eq!(fee_of(&transaction), Ok(5_000));
    }

    /// A relayed cancel pays the fee alone, for either verifier. A second call or another payment is
    /// refused.
    #[test]
    fn a_relayed_cancel_pays_only_its_fee() {
        let wallet = relay().wallet().unwrap();
        let fee = crate::relay_fixture::transfer(wallet, PAYER, 5_000);
        assert_eq!(fee_of(&relay().cancel().unwrap()), Ok(5_000));
        assert_eq!(
            fee_of(&relay().cancel_with(relay().programs.mldsa44, std::slice::from_ref(&fee)).unwrap()),
            Ok(5_000)
        );

        let extra = crate::relay_fixture::transfer(wallet, Address([5; 32]), 1);
        let refused = fee_of(&relay().cancel_with(relay().programs.ed25519, &[fee, extra]).unwrap());
        assert!(refused.is_err());

        let elsewhere = crate::relay_fixture::transfer(wallet, Address([5; 32]), 5_000);
        let refused = fee_of(&relay().cancel_with(relay().programs.ed25519, std::slice::from_ref(&elsewhere)).unwrap());
        assert_eq!(refused, Err("wrong Vector relay payment"));

        let other_verifier = relay().cancel_with(Address([6; 32]), &[elsewhere]).unwrap();
        assert_eq!(fee_of(&other_verifier), Err("wrong Vector relay programs"));
    }

    #[test]
    fn a_relay_refuses_a_priority_fee() {
        let mut transaction = relay().transaction().unwrap();
        transaction.priority_fee_lamports = 1;

        assert_eq!(fee_of(&transaction), Err("a Vector relay pays no priority fee"));
    }

    #[test]
    fn a_relay_refuses_a_missing_or_oversized_compute_limit() {
        let mut transaction = relay().transaction().unwrap();
        transaction.budget.compute_unit_limit = 0;
        assert_eq!(fee_of(&transaction), Err("a Vector relay sets a compute unit limit"));

        transaction.budget.compute_unit_limit = RELAY_COMPUTE_UNIT_LIMIT + 1;
        assert_eq!(fee_of(&transaction), Err("the Vector relay compute unit limit exceeds its bound"));

        transaction.budget = Budget::MAXIMUM;
        assert_eq!(fee_of(&transaction), Err("the Vector relay compute unit limit exceeds its bound"));
    }

    #[test]
    fn a_relay_refuses_a_smaller_loaded_accounts_limit_or_a_larger_heap() {
        let mut transaction = relay().transaction().unwrap();
        transaction.budget.loaded_accounts_data_size_limit = 1;
        assert_eq!(fee_of(&transaction), Err("a Vector relay requests the largest loaded accounts data limit"));

        transaction.budget = Budget { heap_size: RELAY_BUDGET.heap_size + 1, ..RELAY_BUDGET };
        assert_eq!(fee_of(&transaction), Err("the Vector relay heap exceeds its bound"));
    }

    #[test]
    fn a_relay_refuses_the_payer_inside_the_primary_span() {
        let wallet = relay().wallet().unwrap();
        let spend = crate::relay_fixture::transfer(PAYER, Address([5; 32]), 1);
        let rent = crate::relay_fixture::transfer(wallet, PAYER, 1);

        for primary in [spend, rent] {
            let transaction = relay().transaction_with(primary).unwrap();

            assert_eq!(fee_of(&transaction), Err("the relay payer appears inside the primary span"));
        }
    }

    /// A shield's depositor is its third account from the end, and only when it signs.
    #[test]
    fn a_shield_names_its_depositor_third_from_the_end() {
        let depositor = Address([9; 32]);
        let shield = ring_instruction("shield_private", 0, SHIELD_PRIVATE_DECLARED + 5, SHIELD_PRIVATE_DECLARED + 2);
        assert_eq!(shield_depositor(&shield), Some(depositor));

        let unsigned = ring_instruction("shield_private", 0, SHIELD_PRIVATE_DECLARED + 5, 0);
        assert_eq!(shield_depositor(&unsigned), None);
        let transfer =
            ring_instruction("transfer_private", 0, TRANSFER_PRIVATE_DECLARED + 5, TRANSFER_PRIVATE_DECLARED + 2);
        assert_eq!(shield_depositor(&transfer), None);
    }
}
