// The values that a text input takes when its program accepts a fixed set. The names are the words
// that the wallet's pages show for them.

import type { Offered } from "./offered";

/// The label kind of a slot that takes a scope's lock.
export const SCOPE_LOCK_KIND = "scope.lock";

export interface NamedValue {
  name: string;
  /// The text that the program accepts.
  value: string;
  detail: string;
  /// What the list shows in place of `name`, which a command can also type.
  label?: string;
  /// The value applies only when each slot of the action with one of these label kinds holds the
  /// stated value, such as an interface name under the organization that the command names. A
  /// slot that holds nothing yet keeps every value.
  requires?: readonly { kind: string; value: string }[];
}

const SCOPE_LOCKS: readonly NamedValue[] = [
  { name: "editable", value: "editable", detail: "rules can be added and removed" },
  { name: "narrow only", value: "narrowOnly", detail: "rules can only be removed" },
  { name: "frozen", value: "frozen", detail: "no rule can change" },
];

/// The values of a label kind, or none for a slot that takes any text. `offered` adds the values
/// that the page reads, such as the registry's publishers (`Offered.named`).
export function namedValues(
  labelKind: string | null,
  offered?: Pick<Offered, "named">
): readonly NamedValue[] {
  if (labelKind === SCOPE_LOCK_KIND) return SCOPE_LOCKS;

  return labelKind === null ? [] : (offered?.named?.get(labelKind) ?? []);
}

/// The names as a sentence lists them, such as "editable, narrow only or frozen".
export function namesText(values: readonly NamedValue[]): string {
  const names = values.map((one) => one.name);
  return [names.slice(0, -1).join(", "), ...names.slice(-1)]
    .filter((part) => part !== "")
    .join(" or ");
}
