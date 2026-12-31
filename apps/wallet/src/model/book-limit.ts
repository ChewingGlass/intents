// The kind that an `in label book` limit names (`labels::BookLimit`). The stored value is the 32
// bytes of the kind's `KindV1`. A text writes `in label book as <kind>`.

/// The length byte of a `KindV1`, after its 31 bytes of text.
const KIND_LENGTH_AT = 31;
const IN_LABEL_BOOK = 5;

/// The kind that an `in label book` value names: the text of its `KindV1` bytes.
export function bookKindOf(value: Uint8Array): string {
  return new TextDecoder().decode(value.subarray(0, value[KIND_LENGTH_AT] ?? 0));
}

export const bookLimitText = (kind: string): string => `in label book as ${kind}`;

/// What the registry's builder answers for a label book limit that names no kind.
export const NO_LABEL_KIND =
  'A label book limit names the kind of the label, such as "to in label book as wallet".';

/// The kind that the text after a limit's input names, or `undefined` for a text that the
/// registry's builder refuses, such as `in label book` with no kind.
export function bookKindOfText(text: string): string | undefined {
  const kind = text.startsWith("in label book as ") ? text.slice("in label book as ".length) : "";

  return /^[a-z0-9.]{1,31}$/.test(kind) ? kind : undefined;
}

/// The limits that the demand of each input reads: an input's name, its operator and its value.
interface BookLimitHolder {
  name: string;
  operator: number;
  value: string | null;
}

/// The kind that the label book limits on each input demand, by input name. `null` in place of the
/// map when two limits on one input name different kinds: an entry has one kind, so no address
/// holds both.
export function bookDemands(limits: readonly BookLimitHolder[]): Map<string, string> | null {
  const demands = new Map<string, string>();
  for (const { name, operator, value } of limits) {
    if (operator !== IN_LABEL_BOOK) continue;

    const held = demands.get(name);
    if (held !== undefined && held !== value) return null;

    demands.set(name, value ?? "");
  }

  return demands;
}
