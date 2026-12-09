const HARDENED_OFFSET = 0x8000_0000;
const SEGMENT = /^(\d+)(['hH]?)$/;

export class DerivationPathError extends Error {}

const parseSegment = (segment: string): number => {
  const match = SEGMENT.exec(segment);
  if (match === null) {
    throw new DerivationPathError(`Path segment "${segment}" is not a number.`);
  }

  if (match[2] === "") {
    throw new DerivationPathError(
      `Path segment "${segment}" is not hardened. These keys allow only hardened segments.`
    );
  }

  const index = Number(match[1]);
  if (!Number.isSafeInteger(index) || index >= HARDENED_OFFSET) {
    throw new DerivationPathError(`Path segment "${segment}" is out of range.`);
  }

  return index;
};

/** A path of hardened indexes only. `DerivationPath.parse` is the only constructor. */
export class DerivationPath {
  /** Each index without the hardened offset. */
  readonly hardenedIndexes: readonly number[];

  private constructor(hardenedIndexes: readonly number[]) {
    this.hardenedIndexes = hardenedIndexes;
  }

  /** Parses `m/44'/501'/0'/0'`. A segment ends with `'`, `h` or `H`. */
  static parse(text: string): DerivationPath {
    const [root, ...segments] = text.split("/");
    if (root !== "m") {
      throw new DerivationPathError(`Path "${text}" does not start with "m".`);
    }

    return new DerivationPath(segments.map(parseSegment));
  }

  toString(): string {
    return ["m", ...this.hardenedIndexes.map((index) => `${index}'`)].join("/");
  }
}

/** The wire index of a hardened child, as the HMAC input carries it. */
export const wireIndex = (hardenedIndex: number): number => hardenedIndex + HARDENED_OFFSET;

/**
 * Open question: no published path exists for Solana ML-DSA keys. The path must match the one
 * that other wallets use, so one mnemonic restores in each. Every caller passes it explicitly.
 */
export const DEFAULT_DERIVATION_PATH = DerivationPath.parse("m/44'/501'/0'/0'");
