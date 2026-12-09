import { parseMnemonic } from "#/mnemonic";

/** The 24-word mnemonic of the BIP39 test vectors, with all-zero entropy. */
export const BIP39_TEST_MNEMONIC = parseMnemonic(`${"abandon ".repeat(23)}art`);
