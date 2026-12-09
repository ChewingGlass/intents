import { generateMnemonic, validateMnemonic } from "@scure/bip39";
import { wordlist } from "@scure/bip39/wordlists/english.js";

const WORD_COUNT = 24;
const ENTROPY_BITS = 256;

declare const mnemonicBrand: unique symbol;

/** A 24-word English BIP39 mnemonic with a valid checksum. Only this module builds one. */
export type Mnemonic = string & { readonly [mnemonicBrand]: true };

export class MnemonicError extends Error {}

const normalized = (text: string): string => text.trim().split(/\s+/).join(" ");

export const isValidMnemonic = (text: string): boolean => {
  const words = normalized(text);
  return words.split(" ").length === WORD_COUNT && validateMnemonic(words, wordlist);
};

export const parseMnemonic = (text: string): Mnemonic => {
  if (!isValidMnemonic(text)) {
    throw new MnemonicError(`The mnemonic must be ${WORD_COUNT} valid English BIP39 words.`);
  }

  return normalized(text) as Mnemonic;
};

export const newMnemonic = (): Mnemonic => generateMnemonic(wordlist, ENTROPY_BITS) as Mnemonic;
