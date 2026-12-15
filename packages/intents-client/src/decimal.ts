// A decimal that a person types, read without a throw. Empty text, a lone sign and a lone point are
// states of typing, so the result names each one.

/// `whole` and `fraction` hold digits only. `text` is the canonical form: `0.` is `0` and `.5` is `0.5`.
export type ParsedDecimal =
  | { kind: "empty" }
  | { kind: "invalid" }
  | { kind: "valid"; whole: string; fraction: string; text: string };

const DIGITS = /^\d*$/;

export function parseDecimal(input: string): ParsedDecimal {
  const typed = input.trim();
  if (typed === "") return { kind: "empty" };

  const [whole = "", fraction = "", ...rest] = typed.split(".");
  const digits = DIGITS.test(whole) && DIGITS.test(fraction);
  if (rest.length > 0 || !digits || (whole === "" && fraction === "")) return { kind: "invalid" };

  const canonicalWhole = whole === "" ? "0" : whole;
  return {
    kind: "valid",
    whole: canonicalWhole,
    fraction,
    text: fraction === "" ? canonicalWhole : `${canonicalWhole}.${fraction}`,
  };
}

/// A whole number of base units, as digits only.
export function parseWhole(input: string): ParsedDecimal {
  const parsed = parseDecimal(input);
  return parsed.kind === "valid" && (parsed.fraction !== "" || input.includes("."))
    ? { kind: "invalid" }
    : parsed;
}
