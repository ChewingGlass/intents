// The guard's timing rules and this bunker's counter (`counter_layout.txt` in the spec crate). The
// chain holds only the digest and the time of a schedule, so this browser keeps the action that a
// schedule lets run. On another device the owner types the action again, and the wallet finds its
// digest.

import { base58, fromBase58 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { persisted } from "@intents/client/persisted";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { useQuery } from "@tanstack/react-query";
import { z } from "zod";

import { dataView, utf8 } from "@/devnet/bytes";
import { chainOrWallNowMs } from "@/devnet/chain-clock";
import { fail } from "@/devnet/errors";
import { guardConfigAddress } from "@/devnet/guard-lockout";
import type { Planned } from "@/devnet/intent";
import { readAccount } from "@/devnet/rpc";
import { readScope, type ScopeView } from "@/devnet/scope";
import { parseGuardConfig } from "@/devnet/scope-guard";
import type { Session } from "@/devnet/session";
import { interfaceKeyOf, programAddress } from "@/devnet/verifier";
import type { NamedDelay } from "@/model/delay-check";
import type {
  CooldownStamp,
  GuardSchedule,
  RememberedAction,
  ScheduleSlot,
} from "@/model/guard-schedule";
import type { Catalog } from "@/model/publisher-catalog";

/// The Anchor discriminator of `CounterV2`.
const COUNTER_TAG = Uint8Array.of(0xf0, 0x6a, 0x80, 0xf8, 0xcd, 0xf5, 0xb1, 0xce);
const TAIL_LENGTH_OFFSET = 16;
const DOCUMENT_OFFSET = 20;
const DOCUMENT_MAGIC = Uint8Array.of(0x49, 0x4e, 0x54, 0x4e);
const DOCUMENT_KIND_OFFSET = 5;
const GUARD_COUNTER_KIND = 6;
const COUNTER_VERSION_OFFSET = 8;
const COUNTER_VERSION = 2;
const COOLDOWNS_TABLE_OFFSET = 121;
const SCHEDULED_TABLE_OFFSET = 124;
const TABLE_REFERENCE_LENGTH = 3;
const STAMP_LENGTH = 40;
const SCHEDULED_LENGTH = 48;
const KEY_LENGTH = 32;

/// What the counter holds of the schedules and the cooldowns. Free slots are left out.
export interface GuardCounterSchedules {
  slots: ScheduleSlot[];
  cooldowns: CooldownStamp[];
  capacity: number;
}

function malformed(): never {
  return fail({ kind: "wallet", reason: "The scope guard's counter account is invalid." });
}

const hasPrefix = (bytes: Uint8Array, prefix: Uint8Array) =>
  prefix.every((byte, index) => bytes[index] === byte);

const isFree = (key: Uint8Array) => key.every((byte) => byte === 0);

/// The entries of the table whose offset and count sit at `at` of the document.
function entries(document: Uint8Array, at: number, entryLength: number): Uint8Array[] {
  const view = dataView(document);
  const start = view.getUint16(at, true);
  const count = view.getUint8(at + 2);
  if (start + count * entryLength > document.length) return malformed();

  return Array.from({ length: count }, (_, slot) =>
    document.subarray(start + slot * entryLength, start + (slot + 1) * entryLength)
  );
}

const seconds = (entry: Uint8Array, at: number) => Number(dataView(entry).getBigUint64(at, true));

export function parseGuardCounter({ owner, data }: PageAccount): GuardCounterSchedules {
  if (
    owner !== SCOPE_GUARD_PROGRAM ||
    data.length < DOCUMENT_OFFSET ||
    !hasPrefix(data, COUNTER_TAG) ||
    dataView(data).getUint32(TAIL_LENGTH_OFFSET, true) !== data.length - DOCUMENT_OFFSET
  )
    return malformed();

  const document = data.subarray(DOCUMENT_OFFSET);
  if (
    document.length < SCHEDULED_TABLE_OFFSET + TABLE_REFERENCE_LENGTH ||
    !hasPrefix(document, DOCUMENT_MAGIC) ||
    document[DOCUMENT_KIND_OFFSET] !== GUARD_COUNTER_KIND ||
    document[COUNTER_VERSION_OFFSET] !== COUNTER_VERSION
  )
    return malformed();

  const scheduled = entries(document, SCHEDULED_TABLE_OFFSET, SCHEDULED_LENGTH);
  const stamps = entries(document, COOLDOWNS_TABLE_OFFSET, STAMP_LENGTH);

  return {
    capacity: scheduled.length,
    slots: scheduled
      .filter((entry) => !isFree(entry.subarray(0, KEY_LENGTH)))
      .map((entry) => ({
        digest: base58(entry.subarray(0, KEY_LENGTH)),
        at: seconds(entry, KEY_LENGTH),
        expiresAt: seconds(entry, KEY_LENGTH + 8),
      })),
    cooldowns: stamps
      .filter((entry) => !isFree(entry.subarray(0, KEY_LENGTH)))
      .map((entry) => ({
        interfaceKey: base58(entry.subarray(0, KEY_LENGTH)),
        at: seconds(entry, KEY_LENGTH),
      })),
  };
}

/// The counter of `wallet` under `scope`, the PDA `["breaker", scope, wallet]`.
export const guardCounterAddress = (scope: string, wallet: string): Promise<string> =>
  programAddress(SCOPE_GUARD_PROGRAM, [utf8("breaker"), fromBase58(scope), fromBase58(wallet)]);

/// The scope whose guards bind the bunker: its own scope, or the scope that it follows.
async function governingScope(own: string): Promise<ScopeView> {
  const scope = await readScope(own);

  return scope.follows === null ? scope : readScope(scope.follows);
}

/// The schedules of `vault` under the scope guard of its governing scope, or `null` when that scope
/// names no scope guard or holds no config.
export async function readGuardSchedule(
  ownScope: string,
  vault: string
): Promise<GuardSchedule | null> {
  const scope = await governingScope(ownScope);
  if (!scope.guards.some(({ program }) => program === SCOPE_GUARD_PROGRAM)) return null;

  const [configAddress, counterAddress] = await Promise.all([
    guardConfigAddress(scope.address),
    guardCounterAddress(scope.address, vault),
  ]);
  const [config, counter] = await Promise.all([
    readAccount(configAddress),
    readAccount(counterAddress),
  ]);
  if (config === null) return null;

  const held =
    counter === null ? { slots: [], cooldowns: [], capacity: 0 } : parseGuardCounter(counter);

  return { scope: scope.address, timings: parseGuardConfig(config).timings, ...held };
}

export const guardScheduleKey = (vault: string) => ["guard-schedule", vault] as const;

export function useGuardSchedule(ownScope: string, vault: string) {
  return useQuery({
    queryKey: guardScheduleKey(vault),
    queryFn: () => readGuardSchedule(ownScope, vault),
  });
}

const Remembered = z.array(
  z.object({
    digest: z.string(),
    display: z.string(),
    intents: z
      .array(
        z.object({
          interface: z.string(),
          implementation: z.string(),
          inputs: z.record(z.string(), z.unknown()),
        })
      )
      .readonly(),
    delaySeconds: z.number(),
    scheduledAt: z.number(),
    expiresAt: z.number(),
  })
);

const kept = (vault: string) => persisted(`intents:scheduled-actions:${vault}`, Remembered);

/// The actions that this browser scheduled for `vault`.
export const rememberedActions = (vault: string): RememberedAction[] => kept(vault).read() ?? [];

/// Keeps `action` in place of any earlier one with its digest.
export function rememberAction(vault: string, action: RememberedAction): void {
  const others = rememberedActions(vault).filter(({ digest }) => digest !== action.digest);
  kept(vault).write([...others, action]);
}

export function forgetAction(vault: string, digest: string): void {
  kept(vault).write(rememberedActions(vault).filter((action) => action.digest !== digest));
}

/// Keeps only `actions`, the ones that the waiting list still shows.
export function keepActions(vault: string, actions: readonly RememberedAction[]): void {
  kept(vault).write([...actions]);
}

/// The window that `guard.schedule` asks for: none, so the guard gives the longest, 30 days.
export const SCHEDULE_WINDOW_SECONDS = 30 * 24 * 60 * 60;

/// After a text lands, keeps the action whose wait it started, with `display`. The waiting list
/// drops an action once the counter no longer holds its slot, so a run needs no step here.
export function afterDelayedText(planned: Planned, session: Session, display: string): void {
  const { vault } = session.wallet;
  if (planned.delayed === undefined) return;

  const { digest, intents, delaySeconds } = planned.delayed;
  const scheduledAt = Math.floor(chainOrWallNowMs() / 1000);
  rememberAction(vault, {
    digest,
    display,
    intents,
    delaySeconds,
    scheduledAt,
    expiresAt: scheduledAt + SCHEDULE_WINDOW_SECONDS,
  });
}

/// The delays of `schedule`, each named by the catalog action whose scope key it holds. A delay of
/// an action that the catalog does not list keeps its key as its id.
export async function namedDelays(
  schedule: GuardSchedule,
  catalog: Catalog
): Promise<NamedDelay[]> {
  const timed = schedule.timings.filter((timing) => timing.delaySeconds > 0);
  if (timed.length === 0) return [];

  const keyed = await Promise.all(
    catalog.actions.map(async (action) => ({
      id: action.id,
      key: await interfaceKeyOf(`${action.id}@^${action.major}`),
    }))
  );

  return timed.map((timing) => ({
    id: keyed.find(({ key }) => key === timing.interfaceKey)?.id ?? timing.interfaceKey,
    delaySeconds: timing.delaySeconds,
  }));
}
