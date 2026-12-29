// The loosening of a scope that waits for the scope's delay. The registry stores only its digest and
// the time that it was recorded. This browser keeps the edit that it recorded, so the scope page can
// say what waits and run it again once it is ready.

import { fromBase58, toBase64 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { persisted } from "@intents/client/persisted";
import { useQuery } from "@tanstack/react-query";
import { z } from "zod";

import { dataView, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { REGISTRY } from "@/devnet/registry-labels";
import { readAccount } from "@/devnet/rpc";
import type { ScopeView } from "@/devnet/scope";
import { programAddress } from "@/devnet/verifier";

const DISCRIMINATOR = [122, 192, 219, 243, 246, 89, 144, 162];
const ACCOUNT_LENGTH = 56;
const DIGEST_OFFSET = 16;
const RECORDED_AT_OFFSET = 48;
const SECONDS_PER_HOUR = 3600;

/// The edits that a delay holds back. The registry keeps one of them pending at a time.
const DelayedEdit = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("widen"), add: z.array(z.string()).readonly() }),
  /** `replace` holds entries whose stricter limits take the place of the held entries of their rules. */
  z.object({
    kind: z.literal("narrow"),
    remove: z.array(z.string()).readonly(),
    replace: z.array(z.string()).readonly().optional(),
  }),
  z.object({ kind: z.literal("setMaxMessageAge"), seconds: z.number() }),
  z.object({ kind: z.literal("removeGuard"), program: z.string() }),
  z.object({ kind: z.literal("follow"), follows: z.string().nullable() }),
  z.object({ kind: z.literal("setAuthority"), authority: z.string() }),
  z.object({ kind: z.literal("setLoosenDelay"), hours: z.number() }),
  /** `builderSlots` is `seconds` at the cluster's measured slot time, and `shown` names both. */
  z.object({
    kind: z.literal("setMinimumVersionAge"),
    seconds: z.number(),
    builderSlots: z.number(),
    shown: z.string(),
  }),
]);
export type DelayedEdit = z.infer<typeof DelayedEdit>;

export interface PendingChange {
  /// The digest of the change, in base64.
  digest: string;
  recordedAt: number;
}

/// The pending change that the registry's account holds, or `null` when it holds none.
export function parsePendingChange({ owner, data }: PageAccount): PendingChange | null {
  if (
    owner !== REGISTRY ||
    data.length !== ACCOUNT_LENGTH ||
    !DISCRIMINATOR.every((byte, index) => data[index] === byte)
  )
    return fail({ kind: "wallet", reason: "The pending change of the scope is invalid." });

  const digest = data.slice(DIGEST_OFFSET, RECORDED_AT_OFFSET);
  if (digest.every((byte) => byte === 0)) return null;

  return {
    digest: toBase64(digest),
    recordedAt: Number(dataView(data).getBigUint64(RECORDED_AT_OFFSET, true)),
  };
}

export type ChangeReadiness = "waiting" | "ready" | "expired";

/// When a pending change can run, in unix seconds. It stays ready for one more delay.
export function changeWindow(change: PendingChange, loosenDelayHours: number) {
  const delay = loosenDelayHours * SECONDS_PER_HOUR;
  const readyAt = change.recordedAt + delay;

  return { readyAt, expiresAt: readyAt + delay };
}

export function readinessAt(
  { readyAt, expiresAt }: ReturnType<typeof changeWindow>,
  nowSeconds: number
): ChangeReadiness {
  if (nowSeconds < readyAt) return "waiting";

  return nowSeconds < expiresAt ? "ready" : "expired";
}

export async function readPendingChange(scope: string): Promise<PendingChange | null> {
  const address = await programAddress(REGISTRY, [utf8("scope_change"), fromBase58(scope)]);
  const account = await readAccount(address);

  return account === null ? null : parsePendingChange(account);
}

export const pendingChangeKey = (scope: string) => ["scope-change", scope] as const;

/// The pending change of `scope`, `null` when none waits, and `undefined` while it loads.
export function usePendingChange(scope: ScopeView): PendingChange | null | undefined {
  const read = useQuery({
    queryKey: pendingChangeKey(scope.address),
    queryFn: () => readPendingChange(scope.address),
    enabled: scope.loosenDelayHours > 0,
  });

  return scope.loosenDelayHours > 0 ? read.data : null;
}

/// A text whose change waits for the delay: its title, its intents, which finish it when the owner
/// signs them again, and the allow rules that it adds.
const WaitingChange = z.object({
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
  added: z.array(z.string()).readonly(),
});
export type WaitingChange = z.infer<typeof WaitingChange>;

const Remembered = z.object({ digest: z.string(), change: WaitingChange });
const remembered = (scope: string) => persisted(`intents:scope-change:${scope}`, Remembered);

/// Keeps `change` as the change that the registry just recorded for `scope`.
export async function rememberWaitingChange(scope: string, change: WaitingChange): Promise<void> {
  const pending = await readPendingChange(scope);
  if (pending === null) return;

  remembered(scope).write({ digest: pending.digest, change });
}

/// The text behind `pending`, or `null` when another page or wallet recorded it.
export function waitingChangeOf(scope: string, pending: PendingChange): WaitingChange | null {
  const kept = remembered(scope).read();

  return kept !== null && kept.digest === pending.digest ? kept.change : null;
}
