//! The budget and the fee of a relayed Vector transaction, which the Kora gateway and the
//! registry's tests read. A relayer's key pays the network fee and receives the relay fee. It never
//! appears inside an intent's span.

use intents_planner::{Budget, Instruction, Transaction};
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::{Address, EXECUTE, REGISTRY_PROGRAM};
use intents_vector_text::args::VerifyRequestV2;

use crate::vector::VectorPrograms;

const SYSTEM_PROGRAM: Address = Address([0; 32]);

/// The most compute units that a relayed Vector transaction may request. This is the runtime
/// maximum. A relay pays no priority fee, so a high limit costs the relayer nothing.
pub const RELAY_COMPUTE_UNIT_LIMIT: u32 = 1_400_000;

/// The budget of a relayed Vector transaction. A builder that `execute` runs by CPI can need the
/// largest heap. A v1 transaction that sets no loaded accounts limit can load no account, so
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

/// The SOL fee of a relayed Vector transaction: `[Verify] [Advance] [Passthrough]` that signs as the
/// system wallet. The `Passthrough` of an intent or a relayed cancel holds one `execute`, whose fee
/// payer is the relayer and whose relay fee leaves the system wallet. The `Passthrough` of a direct op
/// ends with the transfer of the fee. The relayer appears nowhere else in the calls. `transaction` is a
/// decoded message, so its budget holds what its v1 header requests.
pub fn vector_fee(transaction: &Transaction, programs: VectorPrograms, payer: &Address) -> Result<u64, &'static str> {
    check_relay_budget(transaction)?;
    if transaction.fee_payer != *payer {
        return Err("the relayer is not the fee payer");
    }

    let calls = transaction.instructions.iter().filter(|ix| !ix.is_budget()).collect::<Vec<_>>();
    let [verify, advance, passthrough] = calls.as_slice() else { return Err("wrong Vector relay shape") };
    if ![programs.ed25519, programs.mldsa44].contains(&verify.program)
        || !verify.data.starts_with(&[0])
        || advance.program != programs.core
        || !advance.data.starts_with(&[0])
        || passthrough.program != programs.core
    {
        return Err("wrong Vector relay programs");
    }

    let vector = verify.accounts.first().ok_or("missing Vector signer")?.address;
    if advance.accounts.first().map(|meta| meta.address) != Some(vector) {
        return Err("the Vector signer changed");
    }

    let wallet = intents_registry_client::find_program_address(&[&vector.0], &programs.core)
        .map_err(|_| "invalid Vector system wallet")?;
    let relayed = Relayed { wallet, payer };
    let calls = relayed.system_calls(passthrough, vector)?;
    let head = verify.data.get(1..8).and_then(|head| bytemuck::checked::try_from_bytes::<VerifyRequestV2>(head).ok());

    match head.ok_or("wrong Vector Verify head")? {
        VerifyRequestV2::Execute { .. } | VerifyRequestV2::RelayedCancel { .. } => relayed.execute_fee(&calls),
        VerifyRequestV2::Direct { .. } => relayed.direct_fee(&calls),
        VerifyRequestV2::Cancel { .. } => Err("an unpaid cancel pays no relay fee"),
    }
}

/// The system wallet that pays a relay fee, and the relayer that receives it.
struct Relayed<'a> {
    wallet: Address,
    payer: &'a Address,
}

impl Relayed<'_> {
    /// The calls of a `Passthrough` that `vector` makes as its system wallet.
    fn system_calls<'p>(
        &self,
        passthrough: &'p Instruction,
        vector: Address,
    ) -> Result<Vec<VectorRelayCall<'p>>, &'static str> {
        let [1, 1, 1, count, bytes @ ..] = passthrough.data.as_slice() else { return Err("wrong Vector signing mode") };
        let [_, signer, accounts @ ..] = passthrough.accounts.as_slice() else {
            return Err("missing Passthrough signer");
        };
        if signer.address != vector {
            return Err("the Vector signer changed");
        }

        let mut cursor = intents_spec::invocation::cursor::ByteCursor::new(bytes, "truncated Passthrough");
        let mut accounts = accounts;
        let calls = (0..*count).map(|_| next_vector_call(&mut cursor, &mut accounts)).collect::<Result<Vec<_>, _>>()?;
        if !cursor.rest().is_empty() || !accounts.is_empty() {
            return Err("wrong Vector relay shape");
        }

        Ok(calls)
    }

    /// The relay fee of the one `execute` of an intent or a relayed cancel.
    fn execute_fee(&self, calls: &[VectorRelayCall<'_>]) -> Result<u64, &'static str> {
        let [call] = calls else { return Err("a relayed execute is the only call of its Passthrough") };
        let data = call.data.strip_prefix(&EXECUTE[..]).filter(|_| call.program == REGISTRY_PROGRAM);
        let args = ExecuteArgsView::parse(data.ok_or("wrong Vector relay execute")?)
            .map_err(|_| "wrong Vector relay execute")?;
        let [fee_payer, others @ ..] = call.accounts else { return Err("wrong Vector relay execute") };
        if fee_payer.address != *self.payer {
            return Err("the relayer is not the fee payer of execute");
        }

        if others.iter().any(|meta| meta.address == *self.payer) {
            return Err("the relay payer appears inside the primary span");
        }

        let remaining = others.get(2..).unwrap_or_default();
        let principal = args.principal.and_then(|slot| remaining.get(slot.position()));
        if principal.map(|meta| meta.address) != Some(self.wallet) {
            return Err("wrong Vector relay payment");
        }

        args.relay_fee.ok_or("missing Vector relay payment")
    }

    /// The transfer that ends the calls of a direct op. No call before it names the relayer.
    fn direct_fee(&self, calls: &[VectorRelayCall<'_>]) -> Result<u64, &'static str> {
        let (fee, primary) =
            calls.split_last().filter(|(_, primary)| !primary.is_empty()).ok_or("missing Vector relay tail")?;
        let names_payer = |call: &VectorRelayCall<'_>| {
            call.program == *self.payer || call.accounts.iter().any(|meta| meta.address == *self.payer)
        };
        if primary.iter().any(names_payer) {
            return Err("the relay payer appears inside the primary span");
        }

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
    cursor: &mut intents_spec::invocation::cursor::ByteCursor<'a, &'static str>,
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
    use crate::relay_fixture::{transfer, RelayFixture};

    const PAYER: Address = Address([9; 32]);

    fn relay() -> RelayFixture {
        RelayFixture::new(PAYER, 5_000)
    }

    fn fee_of(transaction: &Transaction) -> Result<u64, &'static str> {
        vector_fee(transaction, relay().programs, &PAYER)
    }

    #[test]
    fn a_relay_with_a_bounded_budget_and_no_priority_fee_pays_its_fee() {
        let wallet = relay().wallet().unwrap();
        let mut transaction = relay().transaction().unwrap();
        assert_eq!(fee_of(&transaction), Ok(5_000));
        assert_eq!(fee_of(&relay().transaction_with(transfer(wallet, Address([3; 32]), 1)).unwrap()), Ok(5_000));

        transaction.budget = Budget { compute_unit_limit: 1, heap_size: 0, ..RELAY_BUDGET };
        assert_eq!(fee_of(&transaction), Ok(5_000));
    }

    /// A relayed cancel pays the fee of an `execute` with no step, for either verifier. A second call
    /// or a verifier of another program is refused.
    #[test]
    fn a_relayed_cancel_pays_only_its_fee() {
        let wallet = relay().wallet().unwrap();
        let execute = relay().fee_only_execute(&[]).unwrap();
        assert_eq!(fee_of(&relay().cancel().unwrap()), Ok(5_000));
        assert_eq!(
            fee_of(&relay().cancel_with(relay().programs.mldsa44, std::slice::from_ref(&execute)).unwrap()),
            Ok(5_000)
        );

        let extra = transfer(wallet, Address([5; 32]), 1);
        let refused = fee_of(&relay().cancel_with(relay().programs.ed25519, &[execute.clone(), extra]).unwrap());
        assert_eq!(refused, Err("a relayed execute is the only call of its Passthrough"));

        let other_verifier = relay().cancel_with(Address([6; 32]), &[execute]).unwrap();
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
    }

    #[test]
    fn a_relay_refuses_a_smaller_loaded_accounts_limit_or_a_larger_heap() {
        let mut transaction = relay().transaction().unwrap();
        transaction.budget.loaded_accounts_data_size_limit = 1;
        assert_eq!(fee_of(&transaction), Err("a Vector relay requests the largest loaded accounts data limit"));

        transaction.budget = Budget { heap_size: RELAY_BUDGET.heap_size + 1, ..RELAY_BUDGET };
        assert_eq!(fee_of(&transaction), Err("the Vector relay heap exceeds its bound"));
    }

    /// The relayer as the source of a transfer in a direct op, as an account that a direct op funds,
    /// or as an account of `execute` other than its fee payer.
    #[test]
    fn a_relay_refuses_the_payer_inside_the_primary_span() {
        let wallet = relay().wallet().unwrap();
        let inside = "the relay payer appears inside the primary span";
        for primary in [transfer(PAYER, Address([5; 32]), 1), transfer(wallet, PAYER, 1)] {
            assert_eq!(fee_of(&relay().transaction_with(primary).unwrap()), Err(inside));
        }

        let named = AccountMeta { address: PAYER, role: AccountRole::Readonly };
        assert_eq!(fee_of(&relay().execute_naming(named).unwrap()), Err(inside));
    }

    /// The fee leaves the system wallet and reaches the relayer, which pays the network fee.
    #[test]
    fn a_relay_fee_from_another_account_or_to_another_payer_is_refused() {
        let elsewhere = Transaction { fee_payer: Address([5; 32]), ..relay().transaction().unwrap() };
        assert_eq!(fee_of(&elsewhere), Err("the relayer is not the fee payer"));

        let principal = relay().execute_with_principal(Address([5; 32])).unwrap();
        assert_eq!(fee_of(&principal), Err("wrong Vector relay payment"));
    }
}
