// The actions behind the counter's schedules, read from the chain. A schedule's transaction holds
// the action as the stated value of the guard's instruction, and each schedule writes the counter, so
// the counter's transactions hold every live schedule. No account stores an action, and any device
// reads the same answer.

import { fromBase58, toBase64 } from "@intents/client/encoding";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { useQuery } from "@tanstack/react-query";
import { z } from "zod";

import { dataView } from "@/devnet/bytes";
import { RPC_URL } from "@/devnet/config";
import { guardCounterAddress } from "@/devnet/guard-schedule";
import { rpc } from "@/devnet/rpc";
import { interfaceKeyOf, statedActionOf } from "@/devnet/verifier";
import type { GuardSchedule, ScheduledAction } from "@/model/guard-schedule";

/// The Anchor discriminator of the guard's `schedule` instruction.
const SCHEDULE_TAG = Uint8Array.of(0x95, 0xcb, 0xe5, 0xd1, 0x2f, 0x33, 0xdd, 0xce);
const LENGTH_BYTES = 4;
/// The newest transactions of the counter that the page reads. A live schedule is at most 30 days
/// old, and each run or schedule writes the counter once.
const HISTORY_LIMIT = 50;

const Signatures = z.array(z.object({ signature: z.string(), err: z.unknown() }));

const Instruction = z.object({ programIdIndex: z.number(), data: z.string() });
const Landed = z.nullable(
  z.object({
    transaction: z.object({ message: z.object({ accountKeys: z.array(z.string()) }) }),
    meta: z.object({
      innerInstructions: z
        .array(z.object({ instructions: z.array(Instruction) }))
        .nullable()
        .optional(),
      loadedAddresses: z
        .object({ writable: z.array(z.string()), readonly: z.array(z.string()) })
        .optional(),
    }),
  })
);

/// The stated value of a `schedule` instruction's data: a `u32` length, then the value.
export function statedValueOf(data: Uint8Array): Uint8Array | null {
  if (!SCHEDULE_TAG.every((byte, index) => data[index] === byte)) return null;

  const start = SCHEDULE_TAG.length + LENGTH_BYTES;
  if (data.length < start) return null;

  const length = dataView(data).getUint32(SCHEDULE_TAG.length, true);
  return data.length < start + length ? null : data.subarray(start, start + length);
}

/// The stated values of the guard's `schedule` instructions in one landed transaction.
async function statedValuesOf(signature: string): Promise<Uint8Array[]> {
  const landed = await rpc(
    "getTransaction",
    [signature, { encoding: "json", commitment: "confirmed", maxSupportedTransactionVersion: 1 }],
    Landed
  );
  if (landed === null) return [];

  const keys = [
    ...landed.transaction.message.accountKeys,
    ...(landed.meta.loadedAddresses?.writable ?? []),
    ...(landed.meta.loadedAddresses?.readonly ?? []),
  ];
  const inner = (landed.meta.innerInstructions ?? []).flatMap(({ instructions }) => instructions);

  return inner
    .filter(({ programIdIndex }) => keys[programIdIndex] === SCOPE_GUARD_PROGRAM)
    .flatMap(({ data }) => statedValueOf(fromBase58(data)) ?? []);
}

const majorOf = (reference: string) => reference.split("@")[1]?.split(".")[0] ?? "1";

async function scheduledAction(value: Uint8Array): Promise<ScheduledAction> {
  const { intent, digest } = await statedActionOf(toBase64(value));
  const id = intent.interface.split("@")[0] ?? intent.interface;

  return {
    digest,
    intent,
    interfaceKey: await interfaceKeyOf(`${id}@^${majorOf(intent.interface)}`),
  };
}

/// The action of each schedule that `schedule` holds, by digest. A schedule whose transaction is
/// older than the history that the page reads stays unknown.
export async function readScheduledActions(
  schedule: GuardSchedule,
  vault: string
): Promise<Map<string, ScheduledAction>> {
  const wanted = new Set(schedule.slots.map(({ digest }) => digest));
  if (wanted.size === 0) return new Map();

  const counter = await guardCounterAddress(schedule.scope, vault);
  const signatures = await rpc(
    "getSignaturesForAddress",
    [counter, { limit: HISTORY_LIMIT }],
    Signatures
  );
  const found = new Map<string, ScheduledAction>();
  for (const { signature, err } of signatures) {
    if (err !== null || found.size === wanted.size) continue;

    for (const value of await statedValuesOf(signature)) {
      const action = await scheduledAction(value);
      if (wanted.has(action.digest)) found.set(action.digest, action);
    }
  }

  return found;
}

export function useScheduledActions(schedule: GuardSchedule | null, vault: string) {
  const digests = schedule?.slots.map(({ digest }) => digest) ?? [];

  return useQuery({
    queryKey: ["scheduled-actions", vault, RPC_URL, digests],
    queryFn: () =>
      schedule === null
        ? new Map<string, ScheduledAction>()
        : readScheduledActions(schedule, vault),
    enabled: digests.length > 0,
    staleTime: Number.POSITIVE_INFINITY,
  });
}
