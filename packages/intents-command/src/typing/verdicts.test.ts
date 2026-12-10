import { describe, expect, it } from "vitest";

import { short } from "#/model/addresses";
import { rawText } from "./verdicts";

// biome-ignore lint/security/noSecrets: a public devnet address.
const ADDRESS = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";

describe("rawText", () => {
  it("takes a line that a person reads", () => {
    expect(rawText("min out: you hold no USDC", ["minOut"])).toBeNull();
    expect(rawText(`Vault 0 (${short(ADDRESS)})`, [])).toBeNull();
    expect(rawText(`send 0.001 sol to ${ADDRESS}`, [], [ADDRESS])).toBeNull();
  });

  it("refuses a raw address, an input key, a brace, a program log and doubled punctuation", () => {
    expect(rawText(`${ADDRESS} is this vault`, [])).toContain("address");
    expect(rawText("minOut: the quote failed", ["minOut"])).toContain("input key");
    expect(rawText('refuses the inputs: {"equals": []}', [])).toContain("brace");
    expect(rawText("Program log: Error: insufficient funds", [])).toContain("program log");
    expect(rawText("the quote failed.. Enter min out", [])).toContain("punctuation");
  });
});
