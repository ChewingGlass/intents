// What a scope lets the owner do. The program knows only `open` and `scoped`. "Editable", "Narrow
// only" and "Frozen" are labels for whether the scope permits the `scope.widen` and `scope.narrow`
// admin intents.

import {
  ADMIN_INTENT_RULES,
  ADMIN_ORGANIZATION_RULE,
  type AdminIntent,
} from "@/devnet/admin-intents";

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

export type ScopeWarning = { kind: "proposeOwnerNotPermitted" };

function assertNever(value: never): never {
  throw new Error(`unhandled value ${JSON.stringify(value)}`);
}

function holdsAny(scope: ScopeEntries, rules: readonly string[]): boolean {
  switch (scope.mode) {
    case "open":
      return true;
    case "scoped":
      return scope.entries.some((entry) => rules.includes(entry.name));
    default:
      return assertNever(scope.mode);
  }
}

export function permitsAdminIntent(scope: ScopeEntries, intent: AdminIntent): boolean {
  return holdsAny(scope, [ADMIN_ORGANIZATION_RULE, ...ADMIN_INTENT_RULES[intent]]);
}

/// A scope that permits `scope.widen` can undo any change, so it is editable whether or not it
/// permits `scope.narrow`.
export function scopeStanding(scope: ScopeEntries): ScopeStanding {
  if (permitsAdminIntent(scope, "widenScope")) return "editable";

  return permitsAdminIntent(scope, "narrowScope") ? "narrowOnly" : "frozen";
}

export function scopeWarnings(scope: ScopeEntries): ScopeWarning[] {
  return permitsAdminIntent(scope, "proposeOwner") ? [] : [{ kind: "proposeOwnerNotPermitted" }];
}

export function describeScopeWarning(warning: ScopeWarning): string {
  switch (warning.kind) {
    case "proposeOwnerNotPermitted":
      return "This scope does not permit the owner.propose intent, so the owner key can never change.";
    default:
      return assertNever(warning.kind);
  }
}

/// The scope after a change, as the program applies it: a widening adds entries, and a narrowing
/// removes them. Each one states the mode after the change.
export type ScopeEdit =
  | { kind: "widen"; add: readonly string[]; mode: ScopeEntries["mode"] }
  | { kind: "narrow"; remove: readonly string[]; mode: ScopeEntries["mode"] };

export function scopeAfter(scope: ScopeEntries, edit: ScopeEdit): ScopeEntries {
  switch (edit.kind) {
    case "widen":
      return {
        mode: edit.mode,
        entries: [...scope.entries, ...edit.add.map((name) => ({ name }))],
      };
    case "narrow":
      return {
        mode: edit.mode,
        entries: scope.entries.filter((entry) => !edit.remove.includes(entry.name)),
      };
    default:
      return assertNever(edit);
  }
}

/// The warnings that a change adds: it drops `owner.propose` where the scope held it.
export function editWarnings(scope: ScopeEntries, edit: ScopeEdit): ScopeWarning[] {
  return scopeWarnings(scope).length === 0 ? scopeWarnings(scopeAfter(scope, edit)) : [];
}
