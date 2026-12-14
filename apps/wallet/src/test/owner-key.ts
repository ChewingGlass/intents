// biome-ignore-all lint/security/noSecrets: a public BIP39 test phrase.
import { parseMnemonic } from "@intents/owner-keys/mnemonic";

/// The 24-word BIP39 test phrase with all-zero entropy.
export const TEST_MNEMONIC = parseMnemonic(`${"abandon ".repeat(23)}art`);
