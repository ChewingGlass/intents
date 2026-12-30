// The registry scope that limits a Vector account, read from devnet. `scope-edit.ts` changes it. The
// authority of an own scope is the account's vault. A shared scope has the authority that its
// creator chose.

import { base58 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import type { GuardTarget } from "@intents/client/vector-create-review";
import { useQuery } from "@tanstack/react-query";

import { dataView } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { REGISTRY } from "@/devnet/registry-labels";
import { readAccount } from "@/devnet/rpc";
import type { Session } from "@/devnet/session";

const DISCRIMINATOR = [212, 27, 141, 63, 221, 164, 102, 214];
/// `SCOPE_VERSION` of the registry.
const SCOPE_VERSION = 7;
const ACCOUNT_PREFIX = 8;
const HEADER_LENGTH = 536;
const ENTRY_COUNT_OFFSET = 532;
const LOOSEN_DELAY_OFFSET = ACCOUNT_PREFIX + 2;
const FOLLOWS_OFFSET = ACCOUNT_PREFIX + 76;
const KIND_OFFSET = ACCOUNT_PREFIX + 75;
const OWN_KIND = 1;
const GUARD_COUNT_OFFSET = ACCOUNT_PREFIX + 109;
const GUARDS_OFFSET = ACCOUNT_PREFIX + 116;
const MINIMUM_VERSION_AGE_OFFSET = ACCOUNT_PREFIX + 508;
const MINIMUM_BUILDER_AGE_OFFSET = ACCOUNT_PREFIX + 516;
const GUARD_LENGTH = 98;
const MAX_GUARDS = 4;
export const ENTRY_LENGTH = 536;
/// `MAX_SCOPE_ENTRIES` of the spec crate: the most entries that the registry lets a scope hold.
export const MAX_SCOPE_ENTRIES = 1024;
/// `MAX_ADDED_SCOPE_ENTRIES` of the spec crate: the most entries that one widening adds.
export const MAX_ADDED_SCOPE_ENTRIES = 19;
const RULE_OFFSET = 32;
const RULE_LENGTH_OFFSET = 248;
const LIMIT_COUNT_OFFSET = 249;
const LIMITS_OFFSET = 250;
const LIMIT_LENGTH = 68;
const LIMIT_VALUE_OFFSET = 32;
const LIMIT_OP_OFFSET = 64;
const LIMIT_BASE_TYPE_OFFSET = 65;
const LIMIT_ARRAY_OFFSET = 66;
/// `EntryEffect` of the registry: 0 allows, 1 restricts.
const EFFECT_OFFSET = 522;
const ALLOW = 0;
const RESTRICT = 1;
const WORD = 32;

export type ScopeLock = "editable" | "narrowOnly" | "frozen";

/// The locks in the order of the registry's lock byte, the loosest first.
export const SCOPE_LOCKS: readonly ScopeLock[] = ["editable", "narrowOnly", "frozen"];

export const SCOPE_LOCK_LABEL: Record<ScopeLock, string> = {
  editable: "Can change",
  narrowOnly: "Allow less only",
  frozen: "Frozen",
};

/// A limit on one input of an intent, as the registry stores it. `input` is the SHA-256 of the
/// input's name. `value` holds the value at its type's width, or the SHA-256 of a string or bytes.
/// `baseType` is the code of the input's base type, and `array` marks an array of it.
export interface RawLimit {
  input: Uint8Array;
  value: Uint8Array;
  op: number;
  baseType: number;
  array: boolean;
}

export interface ScopeRule {
  rule: string;
  limits: RawLimit[];
}

/// A restriction permits nothing. Every step of its rule must hold its limits, whichever rule allows
/// the step. A restriction without limits refuses every step of its rule. `entry` holds its stored
/// bytes, whose SHA-256 names it in a removal.
export type ScopeRestriction = ScopeRule & { entry: Uint8Array };

export interface ScopeView {
  address: string;
  lock: ScopeLock;
  authority: string;
  /// `own` for a wallet's own scope, whose `creator` is the wallet that it governs.
  kind: "own" | "indexed";
  creator: string;
  /// How long a signed text stays valid, in seconds, at most.
  maximumAge: number;
  /// How long a loosening waits before it can apply. `0` applies it at once.
  loosenDelayHours: number;
  /// The scope whose settings the registry enforces instead of this one, or `null`.
  follows: string | null;
  guards: GuardTarget[];
  /// The seconds that a new version waits before a step uses it. `0n` is no wait.
  minimumVersionAgeSeconds: bigint;
  /// The slots that a builder deploy waits before a step calls the builder. `0n` is no wait.
  minimumBuilderAgeSlots: bigint;
  /// The allow entries. One of them must permit a step.
  rules: ScopeRule[];
  restrictions: ScopeRestriction[];
}

function malformed(): never {
  return fail({ kind: "wallet", reason: "The registry scope account is invalid." });
}

/// The scope account at `address`, as the registry lays it out: an 8-byte discriminator, a 524-byte
/// header, a u32 count, then 536-byte entries. An account that another program owns is refused.
export function parseScope(address: string, { owner, data: bytes }: PageAccount): ScopeView {
  const view = dataView(bytes);
  const entryCount = bytes.length < HEADER_LENGTH ? 0 : view.getUint32(ENTRY_COUNT_OFFSET, true);
  const lock = SCOPE_LOCKS[bytes[ACCOUNT_PREFIX + 1] ?? SCOPE_LOCKS.length];
  const guardCount = bytes[GUARD_COUNT_OFFSET] ?? 0;
  if (
    owner !== REGISTRY ||
    lock === undefined ||
    guardCount > MAX_GUARDS ||
    bytes[ACCOUNT_PREFIX] !== SCOPE_VERSION ||
    !DISCRIMINATOR.every((byte, index) => bytes[index] === byte) ||
    bytes.length !== HEADER_LENGTH + entryCount * ENTRY_LENGTH
  )
    return malformed();

  const follows = bytes.subarray(FOLLOWS_OFFSET, FOLLOWS_OFFSET + WORD);

  return {
    address,
    lock,
    authority: base58(bytes.subarray(ACCOUNT_PREFIX + 38, ACCOUNT_PREFIX + 70)),
    kind: bytes[KIND_OFFSET] === OWN_KIND ? "own" : "indexed",
    creator: base58(bytes.subarray(ACCOUNT_PREFIX + 4, ACCOUNT_PREFIX + 4 + WORD)),
    maximumAge: view.getUint32(ACCOUNT_PREFIX + 70, true),
    loosenDelayHours: view.getUint16(LOOSEN_DELAY_OFFSET, true),
    follows: follows.every((byte) => byte === 0) ? null : base58(follows),
    guards: Array.from({ length: guardCount }, (_, slot) => {
      const at = GUARDS_OFFSET + slot * GUARD_LENGTH;

      return {
        program: base58(bytes.subarray(at, at + WORD)),
        config: base58(bytes.subarray(at + WORD, at + 2 * WORD)),
      };
    }),
    minimumVersionAgeSeconds: view.getBigUint64(MINIMUM_VERSION_AGE_OFFSET, true),
    minimumBuilderAgeSlots: view.getBigUint64(MINIMUM_BUILDER_AGE_OFFSET, true),
    ...entriesOf(bytes, entryCount),
  };
}

interface StoredEntries {
  rules: ScopeRule[];
  restrictions: ScopeRestriction[];
}

/// The entries after the header, split by their effect. An unknown effect is refused.
function entriesOf(bytes: Uint8Array, entryCount: number): StoredEntries {
  const entries = Array.from({ length: entryCount }, (_, index) => {
    const start = HEADER_LENGTH + index * ENTRY_LENGTH;
    const length = bytes[start + RULE_LENGTH_OFFSET];
    const rule = bytes.subarray(start + RULE_OFFSET, start + RULE_OFFSET + (length ?? 0));
    const effect = bytes[start + EFFECT_OFFSET];
    if (effect !== ALLOW && effect !== RESTRICT) return malformed();

    const entry: ScopeRule = {
      rule: new TextDecoder("utf-8", { fatal: true }).decode(rule),
      limits: Array.from({ length: bytes[start + LIMIT_COUNT_OFFSET] ?? 0 }, (_, slot) => {
        const at = start + LIMITS_OFFSET + slot * LIMIT_LENGTH;

        return {
          input: bytes.slice(at, at + WORD),
          value: bytes.slice(at + LIMIT_VALUE_OFFSET, at + LIMIT_VALUE_OFFSET + WORD),
          op: bytes[at + LIMIT_OP_OFFSET] ?? 0,
          baseType: bytes[at + LIMIT_BASE_TYPE_OFFSET] ?? 0,
          array: bytes[at + LIMIT_ARRAY_OFFSET] === 1,
        };
      }),
    };

    const stored = bytes.slice(start, start + ENTRY_LENGTH);

    return { entry, stored, restricts: effect === RESTRICT };
  });

  return {
    rules: entries.filter(({ restricts }) => !restricts).map(({ entry }) => entry),
    restrictions: entries
      .filter(({ restricts }) => restricts)
      .map(({ entry, stored }) => ({ ...entry, entry: stored })),
  };
}

export const scopeKey = (scope: string) => ["scope", scope] as const;

/// The account's scope, `undefined` while it loads.
export function useScope(session: Session): ScopeView | undefined {
  const scope = session.wallet.scope.address;
  const read = useQuery({ queryKey: scopeKey(scope), queryFn: () => readScope(scope) });

  return read.data;
}

export async function readScope(address: string): Promise<ScopeView> {
  const account = await readAccount(address);
  if (account === null) return fail({ kind: "wallet", reason: "The scope account is missing." });

  return parseScope(address, account);
}
