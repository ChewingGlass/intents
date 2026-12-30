// What a scope guard's config enforces, read from the guard program's `ConfigV2` account. The
// account holds an Anchor header, the tail's length, and a `GuardConfigDoc`
// (crates/core/spec/src/registry/guard/config_layout.txt).

import { base58 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { type GuardTarget, SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";

import { dataView } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { mintDecimals } from "@/devnet/holdings";
import { readAccount } from "@/devnet/rpc";
import { withDecimals } from "@/devnet/scope-limits";
import { periodText } from "@/model/period";
import { SOL_MINT } from "@/tokens";

/// The Anchor discriminator of `ConfigV2`.
const CONFIG_TAG = Uint8Array.of(0x02, 0x13, 0x8d, 0x0b, 0x47, 0x6a, 0xd3, 0xa6);
const TAIL_LENGTH_OFFSET = 16;
const DOCUMENT_OFFSET = 20;
const DOCUMENT_MAGIC = Uint8Array.of(0x49, 0x4e, 0x54, 0x4e);
const DOCUMENT_KIND_OFFSET = 5;
const GUARD_CONFIG_KIND = 5;
const CONFIG_VERSION_OFFSET = 8;
const CONFIG_VERSION = 3;
const UNLISTED_OFFSET = 9;
const MINTS_TABLE_OFFSET = 50;
const TIMINGS_TABLE_OFFSET = 53;
const TABLE_REFERENCE_LENGTH = 3;
const MINT_LENGTH = 48;
const TIMING_LENGTH = 48;
const WINDOW_OFFSET = 32;
const MODE_OFFSET = 36;
const LIMIT_OFFSET = 40;
const DELAY_OFFSET = 32;
const COOLDOWN_OFFSET = 36;
const DELAY_SINCE_OFFSET = 40;
const PERCENT_DECIMALS = 2;

const MODES: Readonly<Record<number, GuardCap["mode"]>> = { 1: "amount", 2: "percent" };
const UNLISTED: Readonly<Record<number, GuardConfig["unlisted"]>> = {
  0: "refuse",
  1: "unlimited",
};

export interface GuardCap {
  mint: string;
  windowSeconds: number;
  mode: "amount" | "percent";
  /// Base units for an amount, and hundredths of a percent for a percent.
  limit: bigint;
}

/// The delay and the cooldown of one interface. `interfaceKey` is the scope key of the interface at
/// its major version, in base58.
export interface GuardTiming {
  interfaceKey: string;
  delaySeconds: number;
  cooldownSeconds: number;
  /// When the delay last rose, in Unix seconds. A schedule made before it does not count.
  delaySince: number;
}

export interface GuardConfig {
  caps: GuardCap[];
  /// What a mint that no cap names may lose: nothing, or any amount.
  unlisted: "refuse" | "unlimited";
  /// How many intents have a delay or a cooldown.
  timingCount: number;
  timings: GuardTiming[];
}

function malformed(): never {
  return fail({ kind: "wallet", reason: "The scope guard's config account is invalid." });
}

interface Table {
  start: number;
  count: number;
}

/// The table whose offset and count sit at `at` of the document.
function table(document: DataView, at: number, entryLength: number): Table {
  const start = document.getUint16(at, true);
  const count = document.getUint8(at + 2);
  if (start + count * entryLength > document.byteLength) return malformed();

  return { start, count };
}

function cap(document: Uint8Array, view: DataView, at: number): GuardCap {
  return {
    mint: base58(document.subarray(at, at + WINDOW_OFFSET)),
    windowSeconds: view.getUint32(at + WINDOW_OFFSET, true),
    mode: MODES[view.getUint8(at + MODE_OFFSET)] ?? malformed(),
    limit: view.getBigUint64(at + LIMIT_OFFSET, true),
  };
}

function timing(document: Uint8Array, view: DataView, at: number): GuardTiming {
  return {
    interfaceKey: base58(document.subarray(at, at + DELAY_OFFSET)),
    delaySeconds: view.getUint32(at + DELAY_OFFSET, true),
    cooldownSeconds: view.getUint32(at + COOLDOWN_OFFSET, true),
    delaySince: Number(view.getBigUint64(at + DELAY_SINCE_OFFSET, true)),
  };
}

function hasPrefix(bytes: Uint8Array, prefix: Uint8Array): boolean {
  return prefix.every((byte, index) => bytes[index] === byte);
}

/// The `GuardConfigDoc` after the account's Anchor header and the tail's length.
function configDocument({ owner, data }: PageAccount): Uint8Array {
  if (
    owner !== SCOPE_GUARD_PROGRAM ||
    data.length < DOCUMENT_OFFSET ||
    !hasPrefix(data, CONFIG_TAG) ||
    dataView(data).getUint32(TAIL_LENGTH_OFFSET, true) !== data.length - DOCUMENT_OFFSET
  )
    return malformed();

  const document = data.subarray(DOCUMENT_OFFSET);
  if (
    document.length < TIMINGS_TABLE_OFFSET + TABLE_REFERENCE_LENGTH ||
    !hasPrefix(document, DOCUMENT_MAGIC) ||
    document[DOCUMENT_KIND_OFFSET] !== GUARD_CONFIG_KIND ||
    document[CONFIG_VERSION_OFFSET] !== CONFIG_VERSION
  )
    return malformed();

  return document;
}

export function parseGuardConfig(account: PageAccount): GuardConfig {
  const document = configDocument(account);
  const view = dataView(document);
  const mints = table(view, MINTS_TABLE_OFFSET, MINT_LENGTH);
  const timings = table(view, TIMINGS_TABLE_OFFSET, TIMING_LENGTH);

  return {
    unlisted: UNLISTED[view.getUint8(UNLISTED_OFFSET)] ?? malformed(),
    timingCount: timings.count,
    caps: Array.from({ length: mints.count }, (_, slot) =>
      cap(document, view, mints.start + slot * MINT_LENGTH)
    ),
    timings: Array.from({ length: timings.count }, (_, slot) =>
      timing(document, view, timings.start + slot * TIMING_LENGTH)
    ),
  };
}

function unlistedText(unlisted: GuardConfig["unlisted"], capCount: number): string {
  if (unlisted === "unlimited")
    return capCount === 0
      ? "It lets any token leave."
      : "Every other token may leave without a limit.";

  return capCount === 0 ? "It lets no token leave." : "It blocks every other token.";
}

function capText(cap: GuardCap, decimals: number): string {
  const token = cap.mint === SOL_MINT ? "SOL" : cap.mint;
  const most =
    cap.mode === "amount"
      ? `${withDecimals(cap.limit, decimals)} ${token}`
      : `${withDecimals(cap.limit, PERCENT_DECIMALS)}% of the ${token}`;

  return `At most ${most} leaves every ${periodText(BigInt(cap.windowSeconds), "seconds")}.`;
}

/// The config as sentences. `decimals` holds the decimals of each capped mint.
export function guardTexts(config: GuardConfig, decimals: ReadonlyMap<string, number>): string[] {
  const { caps, unlisted, timingCount } = config;
  const timing =
    timingCount === 0
      ? []
      : [
          `It sets a delay or a cooldown on ${timingCount === 1 ? "1 action" : `${timingCount} actions`}.`,
        ];

  return [
    ...caps.map((cap) => capText(cap, decimals.get(cap.mint) ?? 0)),
    unlistedText(unlisted, caps.length),
    ...timing,
  ];
}

/// What `guard` enforces, or nothing for a guard program that the page does not know.
export async function readGuardTexts(guard: GuardTarget): Promise<string[]> {
  if (guard.program !== SCOPE_GUARD_PROGRAM) return [];

  const account = await readAccount(guard.config);
  if (account === null)
    return fail({ kind: "wallet", reason: "The scope guard's config account is missing." });

  const config = parseGuardConfig(account);
  const decimals = await Promise.all(
    config.caps.map(async ({ mint }) => [mint, await mintDecimals(mint)] as const)
  );

  return guardTexts(config, new Map(decimals));
}
