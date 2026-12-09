// The owner's change of the vault's scope. Each change is an admin intent that the owner signs as
// the text of an `execute`: `bunker/scope.widen` adds entries and can open the vault, and
// `bunker/scope.narrow` removes entries and can scope an open vault. The bunker hashes each name
// itself, so the stored list is what the owner read, and the vault pays the rent of each added entry.

import type { BunkerScope } from "@sdp/intents-client/service";
import { useQuery } from "@tanstack/react-query";

import { runAdminIntent } from "@/devnet/admin-intent";
import { readBunkerState } from "@/devnet/bunker-state";
import type { ScopeEdit } from "@/devnet/scope-standing";
import type { Session } from "@/devnet/session";

/// The implementations of the two scope intents.
const SCOPE_INTENT = {
  widen: {
    interface: "bunker/scope.widen@^1",
    implementation: "bunker/bunker.scope.widen@^1",
  },
  narrow: {
    interface: "bunker/scope.narrow@^1",
    implementation: "bunker/bunker.scope.narrow@^1",
  },
} as const;

/// Signs and runs `edit`. Returns the signature of the landed transaction.
export async function submitScopeChange(session: Session, edit: ScopeEdit): Promise<string> {
  const vault = session.bunker.vault;

  switch (edit.kind) {
    case "widen":
      return runAdminIntent(session, {
        ...SCOPE_INTENT.widen,
        inputs: { vault, add: [...edit.add], mode: edit.mode },
      });
    case "narrow":
      return runAdminIntent(session, {
        ...SCOPE_INTENT.narrow,
        inputs: { vault, remove: [...edit.remove], mode: edit.mode },
      });
    default:
      return assertNever(edit);
  }
}

function assertNever(value: never): never {
  throw new Error(`unhandled scope change ${JSON.stringify(value)}`);
}

export const SCOPE_MODE_LABEL: Record<BunkerScope["mode"], string> = {
  open: "Open",
  scoped: "Scoped",
};

/// The bunker's metadata, which holds the scope. It changes only through admin intents.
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
