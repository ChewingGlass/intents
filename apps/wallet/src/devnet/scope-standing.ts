// What a scope lets the owner do. The program knows only `open` and `scoped`. "Editable", "Narrow
// only" and "Frozen" are labels for whether the scope permits the `scope.widen` and `scope.narrow`
// admin intents.

import { ADMIN_INTENT_RULES, type AdminIntent, SET_OWNER_RULE } from "@/devnet/admin-intents";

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
  return holdsAny(scope, ADMIN_INTENT_RULES[intent]);
}

/// Whether the scope permits `owner.set` for a new owner of `kind`.
export function permitsSetOwnerTo(scope: ScopeEntries, kind: keyof typeof SET_OWNER_RULE): boolean {
  return holdsAny(scope, [SET_OWNER_RULE[kind]]);
}

/// A scope that permits `scope.widen` can undo any change, so it is editable whether or not it
/// permits `scope.narrow`.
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
      return "This scope does not permit the owner.set intent, so the owner key can never change.";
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

/// The warnings that a change adds: it drops `owner.set` where the scope held it.
export function editWarnings(scope: ScopeEntries, edit: ScopeEdit): ScopeWarning[] {
  return scopeWarnings(scope).length === 0 ? scopeWarnings(scopeAfter(scope, edit)) : [];
}
