// The owner's change of the vault's scope. The owner signs the text that names each entry, and the
// bunker hashes the names from that text, so the stored list is what the owner read. Kora sponsors
// the fee, and the vault pays the rent of each added entry.

import type { BunkerScope, ScopeMode } from "@sdp/intents-client/service";
import { useQuery } from "@tanstack/react-query";
import { z } from "zod";
import { readBunkerState } from "@/devnet/bunker-state";
import { CLUSTER, RELAY_EXECUTION, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { signOwnerText } from "@/devnet/owner";
import { checkRevocationNonce, type SubmittedRevocation } from "@/devnet/revocation";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { reviewOwnerAuthorization } from "@/devnet/verifier";

export interface ScopeChange {
  add: string[];
  remove: string[];
  mode: ScopeMode;
}

const ScopeWindow = z.object({
  nonce: z.string(),
  issuedAt: z.number().int().nonnegative(),
  expiresAt: z.number().int().nonnegative(),
});

export async function submitScopeChange(
  session: Session,
  change: ScopeChange
): Promise<SubmittedRevocation> {
  const owner = session.owner.address;
  const { bunker, vault, epoch, scope } = await readBunkerState(session.bunker, owner);
  const edit = { add: [...change.add], remove: [...change.remove], mode: change.mode };
  const prepared = await serviceCall(() => service.prepareScope(vault, edit, null));
  const window = ScopeWindow.parse(prepared.authorization);
  const review = await reviewOwnerAuthorization(
    {
      ...edit,
      kind: "scope",
      owner,
      bunker,
      vaultIndex: session.bunker.vaultIndex,
      vault,
      cluster: CLUSTER,
      issuedAt: window.issuedAt,
      expiresAt: window.expiresAt,
    },
    prepared.text
  );
  if (review.nonce !== window.nonce)
    return fail({ kind: "wallet", reason: "The service returned another scope authorization." });

  const authorization = { ...edit, ...window, execution: RELAY_EXECUTION, payers: null };
  await checkRevocationNonce(epoch, review.nonce);
  const signed = await signOwnerText(session.owner, review, bunker);
  const submitted = await serviceCall(() => service.submitScope(vault, authorization, signed));
  const signature =
    submitted.signature ?? fail({ kind: "wallet", reason: "The relay sent no scope change." });

  const kept = scope.entries.filter((entry) => !edit.remove.includes(entry.name));
  const names = [...kept.map((entry) => entry.name), ...edit.add].sort();
  const operation = { kind: "scope", expected: { mode: edit.mode, names } } as const;

  return {
    owner,
    ownerKind: session.owner.kind,
    bunker,
    vault,
    nonce: review.nonce,
    ownerSignature: signed.signature,
    signature,
    operation,
  };
}

export const SCOPE_MODE_LABEL: Record<ScopeMode, string> = {
  open: "Open",
  scoped: "Scoped",
  narrowOnly: "Narrow only",
  frozen: "Frozen",
};

/// The bunker's metadata, which holds the scope. It changes only through the owner's texts.
export function bunkerKey(bunker: string): readonly unknown[] {
  return ["bunker", bunker];
}

/// The vault's scope, or `null` while it loads and before the bunker opens.
export function useBunkerScope(session: Session): BunkerScope | null {
  const bunker = useQuery({
    queryKey: bunkerKey(session.bunker.bunker),
    queryFn: () => readBunkerState(session.bunker, session.owner.address),
  });

  return bunker.data?.scope ?? null;
}
