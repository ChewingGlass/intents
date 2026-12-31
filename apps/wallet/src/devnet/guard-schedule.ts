// The guard's timing rules and this bunker's counter (`counter_layout.txt` and `schedule.rs` in the
// spec crate). The counter document holds the cooldown stamps. The scheduled actions follow it, each
// one a head and then the stated action.

import { base58, fromBase58, toBase64 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { useQuery } from "@tanstack/react-query";

import { dataView, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { guardConfigAddress } from "@/devnet/guard-lockout";
import { readAccount } from "@/devnet/rpc";
import { readScope, type ScopeView } from "@/devnet/scope";
import { parseGuardConfig } from "@/devnet/scope-guard";
import { interfaceKeyOf, programAddress } from "@/devnet/verifier";
import type { NamedDelay } from "@/model/delay-check";
import type { CooldownStamp, GuardSchedule, ScheduleEntry } from "@/model/guard-schedule";
import type { Catalog } from "@/model/publisher-catalog";

/// The Anchor discriminator of `CounterV1`.
const COUNTER_TAG = Uint8Array.of(0x63, 0x2f, 0x09, 0x1b, 0x11, 0x04, 0xd2, 0x90);
const TAIL_LENGTH_OFFSET = 16;
const DOCUMENT_OFFSET = 20;
const DOCUMENT_MAGIC = Uint8Array.of(0x49, 0x4e, 0x54, 0x4e);
const DOCUMENT_KIND_OFFSET = 5;
const DOCUMENT_BODY_LENGTH_OFFSET = 6;
const DOCUMENT_HEADER_LENGTH = 8;
const GUARD_COUNTER_KIND = 6;
const COUNTER_VERSION_OFFSET = 8;
const COUNTER_VERSION = 3;
const COOLDOWNS_TABLE_OFFSET = 121;
const TABLE_REFERENCE_LENGTH = 3;
const STAMP_LENGTH = 40;
const KEY_LENGTH = 32;
/// `ScheduleHeadV1`: the schedule time, the length of the action, then six zero bytes.
const SCHEDULE_HEAD_LENGTH = 16;
const ACTION_LENGTH_OFFSET = 8;

/// What the counter holds of the schedules and the cooldowns. Free cooldown slots are left out.
export interface GuardCounterSchedules {
  entries: ScheduleEntry[];
  cooldowns: CooldownStamp[];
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

/// The scheduled actions after the counter document, in order. Each is a head and then the action.
function scheduleEntries(bytes: Uint8Array): ScheduleEntry[] {
  const found: ScheduleEntry[] = [];
  let at = 0;
  while (at < bytes.length) {
    const head = bytes.subarray(at, at + SCHEDULE_HEAD_LENGTH);
    if (head.length < SCHEDULE_HEAD_LENGTH || !isFree(head.subarray(ACTION_LENGTH_OFFSET + 2)))
      return malformed();

    const end = at + SCHEDULE_HEAD_LENGTH + dataView(head).getUint16(ACTION_LENGTH_OFFSET, true);
    if (end > bytes.length) return malformed();

    found.push({
      at: seconds(head, 0),
      action: toBase64(bytes.subarray(at + SCHEDULE_HEAD_LENGTH, end)),
    });
    at = end;
  }

  return found;
}

export function parseGuardCounter({ owner, data }: PageAccount): GuardCounterSchedules {
  if (
    owner !== SCOPE_GUARD_PROGRAM ||
    data.length < DOCUMENT_OFFSET + DOCUMENT_HEADER_LENGTH ||
    !hasPrefix(data, COUNTER_TAG) ||
    dataView(data).getUint32(TAIL_LENGTH_OFFSET, true) !== data.length - DOCUMENT_OFFSET
  )
    return malformed();

  const tail = data.subarray(DOCUMENT_OFFSET);
  const documentLength =
    DOCUMENT_HEADER_LENGTH + dataView(tail).getUint16(DOCUMENT_BODY_LENGTH_OFFSET, true);
  const document = tail.subarray(0, documentLength);
  if (
    document.length < documentLength ||
    document.length < COOLDOWNS_TABLE_OFFSET + TABLE_REFERENCE_LENGTH ||
    !hasPrefix(document, DOCUMENT_MAGIC) ||
    document[DOCUMENT_KIND_OFFSET] !== GUARD_COUNTER_KIND ||
    document[COUNTER_VERSION_OFFSET] !== COUNTER_VERSION
  )
    return malformed();

  const stamps = entries(document, COOLDOWNS_TABLE_OFFSET, STAMP_LENGTH);

  return {
    entries: scheduleEntries(tail.subarray(documentLength)),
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

const namesTheGuard = (scope: ScopeView) =>
  scope.guards.some(({ program }) => program === SCOPE_GUARD_PROGRAM);

/// The config and the counter of `vault` under `scope`, or `null` when neither exists.
async function scheduleOf(scope: ScopeView, vault: string): Promise<GuardSchedule | null> {
  const guarded = namesTheGuard(scope);
  const [configAddress, counterAddress] = await Promise.all([
    guardConfigAddress(scope.address),
    guardCounterAddress(scope.address, vault),
  ]);
  const [config, counter] = await Promise.all([
    guarded ? readAccount(configAddress) : null,
    readAccount(counterAddress),
  ]);
  if (config === null && counter === null) return null;

  const held = counter === null ? { entries: [], cooldowns: [] } : parseGuardCounter(counter);
  const timings = config === null ? [] : parseGuardConfig(config).timings;

  return { scope: scope.address, guarded: config !== null, timings, ...held };
}

/// The schedules of `vault` under the scope guard of its governing scope, or `null` when that scope
/// names no scope guard, so no delay applies.
export async function readGuardSchedule(
  ownScope: string,
  vault: string
): Promise<GuardSchedule | null> {
  const scope = await governingScope(ownScope);

  return namesTheGuard(scope) ? scheduleOf(scope, vault) : null;
}

/// What waits in the counter of `vault` under its governing scope. A counter keeps its entries when
/// the scope stops naming the guard, so the waiting list still shows them, with no timing.
export async function readWaitingSchedule(
  ownScope: string,
  vault: string
): Promise<GuardSchedule | null> {
  return scheduleOf(await governingScope(ownScope), vault);
}

export const guardScheduleKey = (vault: string) => ["guard-schedule", vault] as const;

export function useGuardSchedule(ownScope: string, vault: string) {
  return useQuery({
    queryKey: guardScheduleKey(vault),
    queryFn: () => readWaitingSchedule(ownScope, vault),
  });
}

/// The delays of `schedule`, each named by the catalog action and the published major whose scope
/// key it holds. A delay that the catalog does not list keeps its key as its id.
export async function namedDelays(
  schedule: GuardSchedule,
  catalog: Catalog
): Promise<NamedDelay[]> {
  const timed = schedule.timings.filter((timing) => timing.delaySeconds > 0);
  if (timed.length === 0) return [];

  const keyed = await Promise.all(
    catalog.actions.flatMap((action) =>
      action.majors.map(async (major) => ({
        id: action.id,
        major,
        key: await interfaceKeyOf(`${action.id}@^${major}`),
      }))
    )
  );

  return timed.map((timing) => {
    const found = keyed.find(({ key }) => key === timing.interfaceKey);

    return {
      id: found?.id ?? timing.interfaceKey,
      major: found?.major ?? null,
      delaySeconds: timing.delaySeconds,
    };
  });
}
