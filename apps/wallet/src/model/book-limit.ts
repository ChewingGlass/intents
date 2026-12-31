// The kind that an `in label book` limit names (`labels::BookLimit`). The stored value is the 32
// bytes of the kind's `KindV1`, or zero for any kind. A text writes `in label book as <kind>`, or
// `in label book` for any kind.

/// The length byte of a `KindV1`, after its 31 bytes of text.
const KIND_LENGTH_AT = 31;

/// The kind that an `in label book` value names: the text of its `KindV1` bytes, or `null` for zero,
/// which admits any kind (`labels::BookLimit`).
export function bookKindOf(value: Uint8Array): string | null {
  const length = value[KIND_LENGTH_AT] ?? 0;

  return length === 0 ? null : new TextDecoder().decode(value.subarray(0, length));
}

/// `in label book`, or `in label book as <kind>` for a limit that names a kind.
export const bookLimitText = (kind: string | null): string =>
  kind === null ? "in label book" : `in label book as ${kind}`;

/// The kind that the text after a limit's input names: `null` for `in label book`, the kind for
/// `in label book as <kind>`, and `undefined` for any other text.
export function bookKindOfText(text: string): string | null | undefined {
  if (text === "in label book") return null;

  const kind = text.startsWith("in label book as ") ? text.slice("in label book as ".length) : "";

  return /^[a-z0-9.]{1,31}$/.test(kind) ? kind : undefined;
}
