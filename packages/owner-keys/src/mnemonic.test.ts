import { describe, expect, it } from "vitest";

import { isValidMnemonic, MnemonicError, newMnemonic, parseMnemonic } from "#/mnemonic";
import { BIP39_TEST_MNEMONIC } from "#/test-mnemonic";

describe("mnemonic", () => {
  it("generates 24 valid words that differ each time", () => {
    const first = newMnemonic();

    expect(first.split(" ")).toHaveLength(24);
    expect(isValidMnemonic(first)).toBe(true);
    expect(newMnemonic()).not.toBe(first);
  });

  it("accepts the BIP39 test mnemonic and tidies its spacing", () => {
    expect(parseMnemonic(`  ${BIP39_TEST_MNEMONIC.replace(/ /g, "  ")}\n`)).toBe(
      BIP39_TEST_MNEMONIC
    );
  });

  it("refuses a bad checksum", () => {
    expect(isValidMnemonic(`${"abandon ".repeat(23)}abandon`)).toBe(false);
    expect(() => parseMnemonic(`${"abandon ".repeat(23)}abandon`)).toThrow(MnemonicError);
  });

  it("refuses a valid mnemonic of another length", () => {
    const twelve = `${"abandon ".repeat(11)}about`;

    expect(isValidMnemonic(twelve)).toBe(false);
  });

  it("refuses a word outside the English list", () => {
    expect(isValidMnemonic(`${"abandon ".repeat(23)}zzzzzz`)).toBe(false);
  });
});
