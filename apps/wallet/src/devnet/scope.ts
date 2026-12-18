// The registry scope that limits a Vector account, read from devnet. `scope-edit.ts` changes it. The
// authority of an own scope is the account's vault. A shared scope has the authority that its
// creator chose.

import { base58, fromBase64 } from "@intents/client/encoding";
import { useQuery } from "@tanstack/react-query";

import { dataView } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { accountInfo } from "@/devnet/rpc";
import type { Session } from "@/devnet/session";

const DISCRIMINATOR = [212, 27, 141, 63, 221, 164, 102, 214];
const ACCOUNT_PREFIX = 8;
const HEADER_LENGTH = 382;
const ENTRY_COUNT_OFFSET = ACCOUNT_PREFIX + 74;
const GUARD_COUNT_OFFSET = ACCOUNT_PREFIX + 111;
const FIRST_GUARD_OFFSET = ACCOUNT_PREFIX + 118;
export const ENTRY_LENGTH = 400;
const RULE_OFFSET = 32;
const RULE_LENGTH_OFFSET = 126;
const LIMIT_COUNT_OFFSET = 127;
const LIMITS_OFFSET = 128;
const LIMIT_LENGTH = 68;
const LIMIT_VALUE_OFFSET = 32;
const LIMIT_OP_OFFSET = 64;
const LIMIT_TYPE_OFFSET = 65;
const WORD = 32;

export type ScopeLock = "editable" | "narrowOnly" | "frozen";

const LOCKS: readonly ScopeLock[] = ["editable", "narrowOnly", "frozen"];

export const SCOPE_LOCK_LABEL: Record<ScopeLock, string> = {
  editable: "Editable",
  narrowOnly: "Narrow only",
  frozen: "Frozen",
};

/// A limit on one input of an intent, as the registry stores it. `input` is the SHA-256 of the
/// input's name. `value` holds the value at its type's width, or the SHA-256 of a string or bytes.
export interface RawLimit {
  input: Uint8Array;
  value: Uint8Array;
  op: number;
  valueType: number;
}

export interface ScopeRule {
  rule: string;
  limits: RawLimit[];
}

export interface ScopeView {
  address: string;
  lock: ScopeLock;
  authority: string;
  /// How long a signed text stays valid, in seconds, at most.
  maximumAge: number;
  guard: { program: string; config: string } | null;
  rules: ScopeRule[];
}

function malformed(): never {
  return fail({ kind: "wallet", reason: "The registry scope account is invalid." });
}

/// The scope account at `address`, as the registry lays it out: an 8-byte discriminator, a 374-byte
/// header, then 400-byte entries. `guard` is the first guard of the list.
export function parseScope(address: string, bytes: Uint8Array): ScopeView {
  const view = dataView(bytes);
  const entryCount = bytes.length < HEADER_LENGTH ? 0 : view.getUint16(ENTRY_COUNT_OFFSET, true);
  const lock = LOCKS[bytes[ACCOUNT_PREFIX + 1] ?? LOCKS.length];
  if (
    lock === undefined ||
    !DISCRIMINATOR.every((byte, index) => bytes[index] === byte) ||
    bytes.length !== HEADER_LENGTH + entryCount * ENTRY_LENGTH
  )
    return malformed();

  const guardProgram = bytes.subarray(FIRST_GUARD_OFFSET, FIRST_GUARD_OFFSET + WORD);
  const guardConfig = bytes.subarray(FIRST_GUARD_OFFSET + WORD, FIRST_GUARD_OFFSET + 2 * WORD);
  const noGuard = bytes[GUARD_COUNT_OFFSET] === 0;

  return {
    address,
    lock,
    authority: base58(bytes.subarray(ACCOUNT_PREFIX + 38, ACCOUNT_PREFIX + 70)),
    maximumAge: view.getUint32(ACCOUNT_PREFIX + 70, true),
    guard: noGuard ? null : { program: base58(guardProgram), config: base58(guardConfig) },
    rules: Array.from({ length: entryCount }, (_, index) => {
      const start = HEADER_LENGTH + index * ENTRY_LENGTH;
      const length = bytes[start + RULE_LENGTH_OFFSET];
      const rule = bytes.subarray(start + RULE_OFFSET, start + RULE_OFFSET + (length ?? 0));

      return {
        rule: new TextDecoder("utf-8", { fatal: true }).decode(rule),
        limits: Array.from({ length: bytes[start + LIMIT_COUNT_OFFSET] ?? 0 }, (_, slot) => {
          const at = start + LIMITS_OFFSET + slot * LIMIT_LENGTH;

          return {
            input: bytes.slice(at, at + WORD),
            value: bytes.slice(at + LIMIT_VALUE_OFFSET, at + LIMIT_VALUE_OFFSET + WORD),
            op: bytes[at + LIMIT_OP_OFFSET] ?? 0,
            valueType: bytes[at + LIMIT_TYPE_OFFSET] ?? 0,
          };
        }),
      };
    }),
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
  const account = await accountInfo(address);
  if (account === null) return fail({ kind: "wallet", reason: "The scope account is missing." });

  return parseScope(address, fromBase64(account.data[0]));
}
