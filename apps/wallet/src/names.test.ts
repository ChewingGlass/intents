import { short } from "@intents/command/model/addresses";
import { OFFERED } from "@intents/command/test/definitions";
import { BOB, SOL, USDC_MINT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { historyParts, inputAddresses, namedParts, namedText, nameText } from "@/names";

import { testWallet } from "@/test/wallet";

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC = "BRjpCHtyQLNCo8gqRUr8jtdAj5AjPYQaoqbvcZiHok1k";
// biome-ignore lint/security/noSecrets: a public devnet address.
const UNNAMED = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";

const wallet = testWallet({ offered: OFFERED });

describe("namedText", () => {
  it("names the bunker itself as the wallet list does, unless its book labels it", () => {
    const self = { name: "Bunker 0", address: UNNAMED };
    const book = [{ name: "savings", address: UNNAMED, kind: "wallet" }];

    expect(namedText(`No SOL leaves ${UNNAMED}`, testWallet({ self }))).toBe(
      "No SOL leaves Bunker 0"
    );
    expect(namedText(`No SOL leaves ${UNNAMED}`, testWallet({ self, book }))).toBe(
      "No SOL leaves savings"
    );
  });

  it("names a suggested token with its short address, and a label of the book alone", () => {
    expect(namedText(`At most 1 ${DEV_USDC} leaves my vault`, wallet)).toBe(
      "At most 1 devUSDC (BRjp…ok1k) leaves my vault"
    );
    expect(namedText(`Send 2 ${USDC_MINT} to ${BOB}`, wallet)).toBe(
      "Send 2 USDC (4zMM…ncDU) to bob"
    );

    const book = [{ name: "devUSDC", address: DEV_USDC, kind: "mint" }];
    expect(namedText(`At most 1 ${DEV_USDC} leaves`, testWallet({ book }))).toBe(
      "At most 1 devUSDC leaves"
    );
  });

  it("names a multisig by the label of the book alone", () => {
    const book = [{ name: "Ops", address: UNNAMED, kind: "multisig" }];
    expect(namedText(`approve in ${UNNAMED}`, testWallet({ book }))).toBe("approve in Ops");
  });

  it("shortens an address that nothing names", () => {
    expect(namedText(`call only ${UNNAMED}, the System program`, wallet)).toBe(
      "call only whir…tyCc, the System program"
    );
  });

  it("names a short address only when one of the intent's own addresses writes it", () => {
    // biome-ignore lint/security/noSecrets: a public devnet address.
    const vault = "5qTRnm1VKGmNsjfcVB2ShScM2Rez3NjjfrXyh7hSYYiY";
    const display = "Deposit 1 SOL into 5qTR…YYiY";
    // biome-ignore lint/security/noSecrets: a display that names a public devnet address.
    const named = "Deposit 1 SOL into Kamino Lend SOL (5qTR…YYiY)";
    expect(namedText(display, wallet, [], [vault])).toBe(named);
    expect(namedText(display, wallet)).toBe(display);
    expect(inputAddresses({ vault, amount: "1", owners: [BOB, "bob"] })).toEqual([vault, BOB]);
  });

  it("leaves a run that is not a whole address as it is", () => {
    const signature = `${DEV_USDC}${DEV_USDC}`;
    const text = `Landed in ${signature} and ${DEV_USDC.slice(0, 40)}`;
    expect(namedText(text, wallet)).toBe(text);
  });
});

describe("the words around an address", () => {
  it("read as a page writes them", () => {
    expect(namedText(`transfer {step 1 received} ${USDC_MINT} to bob`, wallet)).toBe(
      "transfer all of step 1's USDC (4zMM…ncDU) to bob"
    );
    expect(namedText("Set the loosening delay to 1 hours", wallet)).toBe(
      "Set the loosening delay to 1 hour"
    );
  });
});

describe("namedParts", () => {
  it("splits the text at each address that it names, with the name that the page shows", () => {
    expect(namedParts(`Send 2 ${USDC_MINT} to ${BOB}.`, wallet)).toEqual([
      { kind: "text", start: 0, text: "Send 2 " },
      {
        kind: "address",
        start: 7,
        address: USDC_MINT,
        name: { kind: "suggested", label: "USDC", short: "4zMM…ncDU" },
      },
      { kind: "text", start: 7 + USDC_MINT.length, text: " to " },
      {
        kind: "address",
        start: 11 + USDC_MINT.length,
        address: BOB,
        name: { kind: "book", label: "bob" },
      },
      { kind: "text", start: 11 + USDC_MINT.length + BOB.length, text: "." },
    ]);
  });
});

const NO_TOKENS = { offered: null, holdings: [] };
const shown = (parts: ReturnType<typeof historyParts>) =>
  parts.map((part) => (part.kind === "text" ? part.text : nameText(part.name))).join("");

describe("historyParts", () => {
  it("names a recipient of a history row by the label of today's book", () => {
    const book = [{ name: "solflare-main", address: BOB, kind: "wallet" }];
    const today = testWallet({ book, offered: OFFERED });

    expect(shown(historyParts(`Send 0.001 SOL to ${short(BOB)}`, today, [BOB]))).toBe(
      "Send 0.001 SOL to solflare-main"
    );
  });

  it("keeps the address where the row also prints its label, such as the label action", () => {
    const book = [{ name: "USDC", address: USDC_MINT, kind: "mint" }];
    const display = `Label ${short(USDC_MINT)} as USDC`;
    const today = testWallet({ book, offered: OFFERED });

    expect(namedText(display, today, [], [USDC_MINT])).toBe("Label USDC as USDC");
    expect(historyParts(display, today, [USDC_MINT])[1]).toMatchObject({
      name: { kind: "suggested", label: "USDC", short: short(USDC_MINT) },
    });
    expect(shown(historyParts(display, testWallet({ ...NO_TOKENS }), [USDC_MINT]))).toBe(
      `Label ${short(USDC_MINT)} as USDC`
    );
  });

  it("names a token that the vault holds by its symbol and its short address", () => {
    const tokens = testWallet({
      ...NO_TOKENS,
      holdings: [{ ...SOL, mint: UNNAMED, symbol: "BNKR", amount: 2, units: "2" }],
    });

    expect(historyParts(`Send 2 ${short(UNNAMED)}`, tokens, [UNNAMED])).toMatchObject([
      { kind: "text", text: "Send 2 " },
      { kind: "address", name: { kind: "suggested", label: "BNKR", short: short(UNNAMED) } },
    ]);
  });
});
