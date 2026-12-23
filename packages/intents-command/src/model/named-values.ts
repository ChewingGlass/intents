// The values that a text input takes when its program accepts a fixed set. The names are the words
// that the wallet's pages show for them.

/// The label kind of a slot that takes a scope's lock.
export const SCOPE_LOCK_KIND = "scope.lock";

export interface NamedValue {
  name: string;
  /// The text that the program accepts.
  value: string;
  detail: string;
}

const SCOPE_LOCKS: readonly NamedValue[] = [
  { name: "editable", value: "editable", detail: "rules can be added and removed" },
  { name: "narrow only", value: "narrowOnly", detail: "rules can only be removed" },
  { name: "frozen", value: "frozen", detail: "no rule can change" },
];

/// The fixed values of a label kind, or none for a slot that takes any text.
export function namedValues(labelKind: string | null): readonly NamedValue[] {
  return labelKind === SCOPE_LOCK_KIND ? SCOPE_LOCKS : [];
}

/// The names as a sentence lists them, such as "editable, narrow only or frozen".
export function namesText(values: readonly NamedValue[]): string {
  const names = values.map((one) => one.name);
  return [names.slice(0, -1).join(", "), ...names.slice(-1)]
    .filter((part) => part !== "")
    .join(" or ");
}
