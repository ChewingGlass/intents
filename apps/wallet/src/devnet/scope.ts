// The registry scope that limits a Vector account. The page reads the scope account from devnet and
// changes it through registry scope intents, which the scope's authority signs as the text of an
// ordinary intent. The authority of an own scope is the account's vault. A shared scope has the
// authority that its creator chose.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { useQuery } from "@tanstack/react-query";

import { dataView } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { plan, run, signPlanned } from "@/devnet/intent";
import { migrateIntent } from "@/devnet/rotation";
import { accountInfo } from "@/devnet/rpc";
import type { Session } from "@/devnet/session";
import type { WalletScope } from "@/devnet/vector";
import { chooseScope, recordWallet, rememberActiveWallet } from "@/devnet/wallet-records";

const DISCRIMINATOR = [212, 27, 141, 63, 221, 164, 102, 214];
const ACCOUNT_PREFIX = 8;
const HEADER_LENGTH = 148;
export const ENTRY_LENGTH = 400;
const RULE_OFFSET = 32;
const RULE_LENGTH_OFFSET = 126;
const LIMIT_COUNT_OFFSET = 127;
const EMPTY = new Uint8Array(32);

export type ScopeLock = "editable" | "narrowOnly" | "frozen";

const LOCKS: readonly ScopeLock[] = ["editable", "narrowOnly", "frozen"];

export const SCOPE_LOCK_LABEL: Record<ScopeLock, string> = {
  editable: "Editable",
  narrowOnly: "Narrow only",
  frozen: "Frozen",
};

export interface ScopeRule {
  rule: string;
  /// How many limits on the intent's inputs the rule holds.
  limits: number;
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

/// The scope account at `address`, as the registry lays it out: an 8-byte discriminator, a 140-byte
/// header, then 400-byte entries.
export function parseScope(address: string, bytes: Uint8Array): ScopeView {
  const view = dataView(bytes);
  const entryCount = bytes.length < HEADER_LENGTH ? 0 : view.getUint16(ACCOUNT_PREFIX + 138, true);
  const lock = LOCKS[bytes[ACCOUNT_PREFIX + 1] ?? LOCKS.length];
  if (
    lock === undefined ||
    !DISCRIMINATOR.every((byte, index) => bytes[index] === byte) ||
    bytes.length !== HEADER_LENGTH + entryCount * ENTRY_LENGTH
  )
    return malformed();

  const guardProgram = bytes.subarray(ACCOUNT_PREFIX + 74, ACCOUNT_PREFIX + 106);
  const guardConfig = bytes.subarray(ACCOUNT_PREFIX + 106, ACCOUNT_PREFIX + 138);
  const noGuard = guardProgram.every((byte, i) => byte === EMPTY[i]);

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
        limits: bytes[start + LIMIT_COUNT_OFFSET] ?? 0,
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

/// A change of the scope, each one a registry intent that the scope's authority signs.
export type ScopeEdit =
  | { kind: "widen"; add: readonly string[] }
  | { kind: "narrow"; remove: readonly string[] }
  | { kind: "setLock"; lock: ScopeLock }
  | { kind: "setMaxMessageAge"; seconds: number };

/// The inputs of the `chewing.glass/scope.*` interface that each edit runs. A widening's entries are
/// rules, each one optionally followed by ` where <input> <op> <value>` limits.
function changeOf(edit: ScopeEdit): { name: string; inputs: Record<string, unknown> } {
  switch (edit.kind) {
    case "widen":
      return { name: "scope.widen", inputs: { entries: edit.add } };
    case "narrow":
      return { name: "scope.narrow", inputs: { remove: edit.remove } };
    case "setLock":
      return { name: "scope.setLock", inputs: { lock: edit.lock } };
    case "setMaxMessageAge":
      return { name: "scope.setMaxMessageAge", inputs: { seconds: String(edit.seconds) } };
    default:
      return edit satisfies never;
  }
}

export function intentOf(session: Session, scope: string, edit: ScopeEdit) {
  const { name, inputs } = changeOf(edit);

  return {
    interface: `chewing.glass/${name}@^1`,
    implementation: `chewing.glass/sdp.${name}@^1`,
    inputs: { scope, authority: session.wallet.vault, ...inputs },
  };
}

/// Signs and runs `edit`. Returns the signature of the landed transaction.
export async function submitScopeChange(session: Session, edit: ScopeEdit): Promise<string> {
  return landed(
    intentOf(session, session.wallet.scope.address, edit),
    session,
    "The relay landed no scope change."
  );
}

export function describeEdit(edit: ScopeEdit): string {
  switch (edit.kind) {
    case "widen":
      return `Add ${edit.add.join(", ")}.`;
    case "narrow":
      return `Remove ${edit.remove.join(", ")}.`;
    case "setLock":
      return `Set the lock to ${SCOPE_LOCK_LABEL[edit.lock]}.`;
    case "setMaxMessageAge":
      return `Allow a signed text to stay valid for ${edit.seconds} seconds at most.`;
    default:
      return edit satisfies never;
  }
}

/// Whether the lock lets the authority run `edit`. `narrowOnly` refuses a widening, and `frozen`
/// refuses every change.
export function lockPermits(lock: ScopeLock, edit: ScopeEdit): boolean {
  switch (lock) {
    case "editable":
      return true;
    case "narrowOnly":
      return edit.kind === "narrow" || edit.kind === "setLock";
    case "frozen":
      return false;
    default:
      return lock satisfies never;
  }
}

/// Moves a wallet into the shared scope at `scope`. The owner's key runs a `Migrate` to the same key
/// with `scope` set. The wallet keeps its address and its vault.
export async function joinSharedScope(
  session: Session,
  scope: string
): Promise<{ signature: string; session: Session }> {
  const { wallet, owner } = session;
  const joined: WalletScope = { kind: "shared", address: scope };
  const signature = await landed(
    migrateIntent(session, owner.address, joined),
    session,
    "No migration landed."
  );
  chooseScope(owner.address, scope);
  recordWallet(owner.address, wallet.address);
  rememberActiveWallet(owner.address, wallet.address);
  const moved = { ...wallet, scope: joined, migrated: true };

  return {
    signature,
    session: {
      ...session,
      wallet: moved,
      wallets: session.wallets.map((entry) => (entry.address === wallet.address ? moved : entry)),
    },
  };
}

async function landed(
  intent: Parameters<typeof plan>[0],
  session: Session,
  missing: string
): Promise<string> {
  const planned = await plan(intent, session, []);
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, []);

  return ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: missing });
}
