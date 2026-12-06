// The owner's change of the vault's scope. The owner signs the text that names each entry, and the
// bunker hashes the names from that text, so the stored list is what the owner read. Kora sponsors
// the fee, and the vault pays the rent of each added entry.

import type { BunkerScope, ScopeMode } from "@sdp/intents-client/service";
import { useQuery } from "@tanstack/react-query";
import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { signOwnerText } from "@/devnet/owner";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";

export interface ScopeChange {
  add: string[];
  remove: string[];
  mode: ScopeMode;
}

/// Returns the signature of the change's transaction.
export async function changeScope(session: Session, change: ScopeChange): Promise<string> {
  const vault = session.bunker.vault;
  const prepared = await serviceCall(() => service.prepareScope(vault, change, null));
  const signature = await signOwnerText(session.owner, prepared.text);
  const submitted = await serviceCall(() =>
    service.submitScope(vault, prepared.authorization, signature)
  );

  return submitted.signature ?? fail({ kind: "wallet", reason: "The relay sent no scope change." });
}

export const SCOPE_MODE_LABEL: Record<ScopeMode, string> = {
  open: "Open",
  scoped: "Scoped",
  narrowOnly: "Narrow only",
  frozen: "Frozen",
};

/// The bunker's metadata, which holds the scope. It changes only through the owner's texts.
export function bunkerKey(owner: string): readonly unknown[] {
  return ["bunker", owner];
}

/// The vault's scope, or `null` while it loads and before the bunker opens.
export function useBunkerScope(owner: string): BunkerScope | null {
  const bunker = useQuery({ queryKey: bunkerKey(owner), queryFn: () => service.bunker(owner) });

  return bunker.data?.scope ?? null;
}
