// Base58 addresses: a check for a pasted one, and stable example ones for the mock.

// biome-ignore lint/security/noSecrets: the base58 alphabet.
const BASE58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// The bytes of a base58 string, or null when a character is not base58.
function decodeBase58(text: string): number[] | null {
  const digits = [...text].map((character) => BASE58.indexOf(character));
  if (digits.some((digit) => digit === -1)) return null;

  const value = digits.reduce((total, digit) => total * 58n + BigInt(digit), 0n);
  const hex = value.toString(16);
  const body = hex.length % 2 === 0 ? hex : `0${hex}`;
  const leadingZeros = text.length - text.replace(/^1+/, "").length;

  return [
    ...Array(leadingZeros).fill(0),
    ...(body.match(/../g) ?? []).map((pair) => Number.parseInt(pair, 16)),
  ];
}

export function isAddress(text: string): boolean {
  return decodeBase58(text)?.length === 32;
}

export function short(address: string): string {
  return `${address.slice(0, 4)}…${address.slice(-4)}`;
}
