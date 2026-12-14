// The registry scope that limits a Vector account. The page reads the scope account from devnet and
// changes it through registry scope intents, which the scope's authority, the account's vault, signs
// as the text of an ordinary intent. An account whose identity names no scope runs under the default
// scope, which is frozen and has no authority.

import { base58, fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import { useQuery } from "@tanstack/react-query";

import { dataView, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { plan, run, signPlanned } from "@/devnet/intent";
import { REGISTRY } from "@/devnet/registry-labels";
import { migrateIntent } from "@/devnet/rotation";
import { accountInfo } from "@/devnet/rpc";
import type { Session } from "@/devnet/session";
import { DEFAULT_SCOPE } from "@/devnet/vector";
import { programAddress } from "@/devnet/verifier";
import { chooseScope, recordWallet, rememberActiveWallet } from "@/devnet/wallet-records";

const DISCRIMINATOR = [212, 27, 141, 63, 221, 164, 102, 214];
const ACCOUNT_PREFIX = 8;
const HEADER_LENGTH = 148;
const ENTRY_LENGTH = 400;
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

/// The account's scope, `undefined` while it loads. An account that names no scope has the default
/// scope.
export function useScope(session: Session): ScopeView | undefined {
  const scope = session.wallet.scope ?? DEFAULT_SCOPE;
  const read = useQuery({
    queryKey: scopeKey(scope),
    queryFn: async () => {
      const account = await accountInfo(scope);
      if (account === null)
        return fail({ kind: "wallet", reason: "The scope account is missing." });

      return parseScope(scope, fromBase64(account.data[0]));
    },
  });

  return read.data;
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

function intentOf(session: Session, scope: string, edit: ScopeEdit) {
  const { name, inputs } = changeOf(edit);

  return {
    interface: `chewing.glass/${name}@^1`,
    implementation: `chewing.glass/sdp.${name}@^1`,
    inputs: { scope, authority: session.wallet.vault, ...inputs },
  };
}

/// Signs and runs `edit`. Returns the signature of the landed transaction.
export async function submitScopeChange(session: Session, edit: ScopeEdit): Promise<string> {
  const { scope } = session.wallet;
  if (scope === null)
    return fail({
      kind: "wallet",
      reason: "The default scope cannot change. Use your own scope first.",
    });

  const planned = await plan(intentOf(session, scope, edit), session, []);
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, []);

  return (
    ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: "The relay landed no scope change." })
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

/// The index of the scope that a wallet creates for itself. The wallet's vault is the creator, so
/// the index counts the scopes of that vault.
const OWN_SCOPE_INDEX = 0;

/// The rules of a wallet's own scope: the default rules, then the added ones.
export const ownScopeRules = (defaults: readonly string[], added: readonly string[]): string[] => [
  ...new Set([...defaults, ...added]),
];

/// The account of the scope that `vault` creates at `OWN_SCOPE_INDEX`.
export function ownScopeAddress(vault: string): Promise<string> {
  const index = new Uint8Array(2);
  dataView(index).setUint16(0, OWN_SCOPE_INDEX, true);

  return programAddress(REGISTRY, [utf8("scope"), fromBase58(vault), index]);
}

/// Moves a wallet from the default scope to its own. The vault creates the scope through
/// `scope.create`, and the owner's key then runs a `Migrate` to the same key in that scope. A
/// scope that an earlier attempt created is kept, so a failed `Migrate` runs again alone.
export async function moveToOwnScope(
  session: Session,
  rules: readonly string[]
): Promise<{ signatures: string[]; session: Session }> {
  const { wallet, owner } = session;
  if (wallet.scope !== null)
    return fail({ kind: "wallet", reason: "This wallet already has its own scope." });

  const scope = await ownScopeAddress(wallet.vault);
  const signatures: string[] = [];

  if ((await accountInfo(scope)) === null) {
    const create = {
      interface: "chewing.glass/scope.create@^1",
      implementation: "chewing.glass/sdp.scope.create@^1",
      inputs: { creator: wallet.vault, index: String(OWN_SCOPE_INDEX), entries: rules },
    };
    signatures.push(await landed(create, session, "The relay landed no scope."));
  }

  signatures.push(
    await landed(migrateIntent(session, owner.address, scope), session, "No migration landed.")
  );
  chooseScope(owner.address, scope);
  recordWallet(owner.address, wallet.address);
  rememberActiveWallet(owner.address, wallet.address);
  const moved = { ...wallet, scope, migrated: true };

  return {
    signatures,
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
