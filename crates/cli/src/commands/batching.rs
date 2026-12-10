//! How `apply` sends many registry steps fast: every buffer write at once, then several steps in
//! one transaction. The steps keep their order, because the instructions of one transaction run in
//! order and each transaction lands before the next one is sent.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use sdp_intents_client::{Blockhash, Client, Keypair, MessageVersion, Signer as _, WireMessage};
use sdp_intents_planner::{Budget, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

use crate::sync::{Step, StepSigner, StepTransaction};

use super::registry::{instruction, SyncArgs, REGISTRY_BUDGET};

/// The budget of a transaction of several steps: the most compute units that a transaction can use.
const PACKED_BUDGET: Budget = Budget { compute_unit_limit: 1_400_000, ..REGISTRY_BUDGET };

/// Whether `transaction` writes a buffer and nothing else. The writer also signs other steps, such
/// as the creation of an organization, and those keep their place.
pub(super) fn is_write(transaction: &StepTransaction) -> bool {
    let write = instruction_discriminator("write_buffer");

    transaction.signer == StepSigner::Writer
        && transaction.instructions.iter().all(|instruction| instruction.data.starts_with(&write))
}

pub(super) fn writes(step: &Step) -> impl Iterator<Item = &StepTransaction> {
    step.transactions.iter().filter(|transaction| is_write(transaction))
}

fn authority_transactions(step: &Step) -> impl Iterator<Item = &StepTransaction> {
    step.transactions.iter().filter(|transaction| !is_write(transaction))
}

/// Whether no two steps write the same buffer. A buffer's address comes from 4 bytes of its
/// document's hash, so two documents can share one, and then their writes must stay in step order.
pub(super) fn buffers_are_distinct(steps: &[Step]) -> bool {
    let buffer = |transaction: &StepTransaction| {
        transaction.instructions.first().and_then(|first| first.accounts.get(1)).map(|meta| meta.address)
    };
    let per_step: Vec<HashSet<Option<Address>>> = steps.iter().map(|step| writes(step).map(buffer).collect()).collect();
    let count = per_step.iter().map(HashSet::len).sum::<usize>();

    !per_step.iter().flatten().any(Option::is_none)
        && per_step.into_iter().flatten().collect::<HashSet<_>>().len() == count
}

/// Sends `writes` on `args.parallel_writes` threads, each with its own client.
pub(super) fn send_parallel(args: &SyncArgs, keypair: &Keypair, writes: &[&StepTransaction]) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let worker = || {
        let client = Client::new(&args.rpc);

        while let Some(write) = writes.get(next.fetch_add(1, Ordering::Relaxed)) {
            send(&client, keypair, &[write], REGISTRY_BUDGET).map_err(|error| format!("write a buffer: {error}"))?;
        }

        Ok::<_, String>(())
    };

    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..args.parallel_writes).map(|_| scope.spawn(worker)).collect();

        workers.into_iter().try_for_each(|handle| handle.join().map_err(|_| "a buffer write panicked".to_owned())?)
    })
}

/// Sends the authority's transactions of `steps`, whose buffers are written, up to `per_transaction`
/// steps in each transaction. A transaction that the cluster refuses is sent again one transaction
/// per step, so that the error names its step.
pub(super) fn send_packed(
    client: &Client,
    keypair: &Keypair,
    steps: &[Step],
    per_transaction: usize,
) -> Result<(), String> {
    for pack in packs(keypair, steps, per_transaction) {
        let transactions: Vec<_> = pack.iter().copied().flat_map(authority_transactions).collect();
        let together = match pack.len() {
            1 => Err("one step".to_owned()),
            _ => send(client, keypair, &transactions, PACKED_BUDGET),
        };

        if let Err(error) = together {
            if pack.len() > 1 {
                eprintln!("a transaction of {} steps failed, so each step is sent alone: {error}", pack.len());
            }

            pack.iter().try_for_each(|step| send_step(client, keypair, step))?;
        }

        pack.iter().for_each(|step| println!("{}", step.description));
    }

    Ok(())
}

fn send_step(client: &Client, keypair: &Keypair, step: &Step) -> Result<(), String> {
    authority_transactions(step).try_for_each(|transaction| {
        send(client, keypair, &[transaction], REGISTRY_BUDGET).map_err(|error| format!("{}: {error}", step.description))
    })
}

/// Consecutive steps, at most `per_transaction` in each group, whose transactions fit one message.
fn packs<'s>(keypair: &Keypair, steps: &'s [Step], per_transaction: usize) -> Vec<Vec<&'s Step>> {
    steps.iter().fold(Vec::new(), |mut packs: Vec<Vec<&Step>>, step| {
        let joins = packs.last().is_some_and(|last| {
            let transactions: Vec<_> = last.iter().copied().chain([step]).flat_map(authority_transactions).collect();

            last.len() < per_transaction && fits_one_message(keypair, &transactions)
        });

        match packs.last_mut() {
            Some(last) if joins => last.push(step),
            _ => packs.push(vec![step]),
        }

        packs
    })
}

fn packed(keypair: &Keypair, transactions: &[&StepTransaction], budget: Budget) -> Transaction {
    Transaction {
        fee_payer: Address(keypair.pubkey().to_bytes()),
        instructions: transactions.iter().flat_map(|transaction| &transaction.instructions).map(instruction).collect(),
        budget,
        priority_fee_lamports: 0,
    }
}

fn fits_one_message(keypair: &Keypair, transactions: &[&StepTransaction]) -> bool {
    WireMessage::compile(&packed(keypair, transactions, PACKED_BUDGET), Blockhash::default(), MessageVersion::V1, &[])
        .is_ok_and(|message| message.check_size().is_ok())
}

fn send(client: &Client, keypair: &Keypair, transactions: &[&StepTransaction], budget: Budget) -> Result<(), String> {
    client.send(&packed(keypair, transactions, budget), &[keypair]).map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use sdp_intents_registry_client::write_buffer;

    use super::*;

    fn publish_step(buffer: Address) -> Step {
        let writer = Address([1; 32]);
        let part = |offset| StepTransaction {
            signer: StepSigner::Writer,
            instructions: vec![write_buffer(&writer, &buffer, 7, 1600, offset, &[0; 800]).unwrap()],
            intent: None,
        };

        Step { description: "publish".to_owned(), transactions: vec![part(0), part(800)] }
    }

    /// The parts of one step share its buffer. Two steps that share a buffer keep their writes in
    /// step order.
    #[test]
    fn writes_go_first_only_when_each_step_has_its_own_buffer() {
        let (first, second) = (Address([2; 32]), Address([3; 32]));

        assert!(buffers_are_distinct(&[publish_step(first), publish_step(second)]));
        assert!(!buffers_are_distinct(&[publish_step(first), publish_step(first)]));
    }

    /// The writer also signs the creation of an organization, which is no buffer write.
    #[test]
    fn only_a_buffer_write_goes_first() {
        let creation = || {
            let mut step = authority_step(8);
            step.transactions.iter_mut().for_each(|transaction| transaction.signer = StepSigner::Writer);
            step
        };

        assert!(publish_step(Address([2; 32])).transactions.iter().all(is_write));
        assert!(!creation().transactions.iter().any(is_write));
        assert!(buffers_are_distinct(&[creation(), creation()]));
    }

    fn authority_step(data_len: usize) -> Step {
        let meta = |byte| sdp_intents_registry_client::Meta {
            address: Address([byte; 32]),
            role: sdp_intents_spec::AccountRole::Writable,
        };
        let instruction = sdp_intents_registry_client::RegistryInstruction {
            accounts: vec![meta(4), meta(5)],
            data: vec![0; data_len],
        };
        let transaction =
            StepTransaction { signer: StepSigner::Authority, instructions: vec![instruction], intent: None };

        Step { description: "step".to_owned(), transactions: vec![transaction] }
    }

    /// A group holds at most the asked number of steps, and only steps that fit one message.
    #[test]
    fn packs_hold_consecutive_steps_that_fit_one_message() {
        let keypair = Keypair::new();
        let small: Vec<_> = (0..5).map(|_| authority_step(100)).collect();
        let sizes =
            |steps: &[Step], most| packs(&keypair, steps, most).iter().map(|pack| pack.len()).collect::<Vec<_>>();

        assert_eq!(sizes(&small, 2), [2, 2, 1]);
        assert_eq!(sizes(&small, 8), [5]);

        let large: Vec<_> = (0..3).map(|_| authority_step(1500)).collect();
        assert_eq!(sizes(&large, 8), [2, 1]);
    }
}
