// What a scope lets the owner do. The program knows only `open` and `scoped`. "Editable", "Narrow
// only" and "Frozen" are labels for whether the scope permits the `widen_scope` and `narrow_scope`
// admin intents.

import type { BunkerScope } from "@sdp/intents-client/service";

import { ADMIN_INTENT_RULE, type AdminIntent } from "@/devnet/admin-intents";

export interface ScopeEntries {
  mode: "open" | "scoped";
  entries: readonly { name: string }[];
}

export type ScopeStanding = "editable" | "narrowOnly" | "frozen";

export const SCOPE_STANDING_LABEL: Record<ScopeStanding, string> = {
  editable: "Editable",
  narrowOnly: "Narrow only",
  frozen: "Frozen",
};

export type ScopeWarning = { kind: "setOwnerNotPermitted" };

function assertNever(value: never): never {
  throw new Error(`unhandled value ${JSON.stringify(value)}`);
}

export function permitsAdminIntent(scope: ScopeEntries, intent: AdminIntent): boolean {
  switch (scope.mode) {
    case "open":
      return true;
    case "scoped":
      return scope.entries.some((entry) => entry.name === ADMIN_INTENT_RULE[intent]);
    default:
      return assertNever(scope.mode);
  }
}

/// A scope that permits `widen_scope` can undo any change, so it is editable whether or not it
/// permits `narrow_scope`.
export function scopeStanding(scope: ScopeEntries): ScopeStanding {
  if (permitsAdminIntent(scope, "widenScope")) return "editable";

  return permitsAdminIntent(scope, "narrowScope") ? "narrowOnly" : "frozen";
}

export function scopeWarnings(scope: ScopeEntries): ScopeWarning[] {
  return permitsAdminIntent(scope, "setOwner") ? [] : [{ kind: "setOwnerNotPermitted" }];
}

export function describeScopeWarning(warning: ScopeWarning): string {
  switch (warning.kind) {
    case "setOwnerNotPermitted":
      return "This scope does not permit the set owner intent, so the owner key can never change.";
    default:
      return assertNever(warning.kind);
  }
}

/// TEMPORARY: reads a scope of the layout that is onchain today as the new model. The mapping is
/// the migration's. Delete it when the onchain scope mode has only `open` and `scoped`.
export function scopeEntriesOf(scope: BunkerScope): ScopeEntries {
  const adminRules = (intents: readonly AdminIntent[]) =>
    intents.map((intent) => ({ name: ADMIN_INTENT_RULE[intent] }));

  switch (scope.mode) {
    case "open":
      return { mode: "open", entries: scope.entries };
    case "scoped":
      return {
        mode: "scoped",
        entries: [
          ...scope.entries,
          ...adminRules(["widenScope", "narrowScope", "setOwner", "configure"]),
        ],
      };
    case "narrowOnly":
      return {
        mode: "scoped",
        entries: [...scope.entries, ...adminRules(["narrowScope", "setOwner", "configure"])],
      };
    case "frozen":
      return {
        mode: "scoped",
        entries: [...scope.entries, ...adminRules(["setOwner", "configure"])],
      };
    default:
      return assertNever(scope.mode);
  }
}
