import { OFFERED } from "@intents/command/test/definitions";
import { BOB, USDC_MINT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { displayTitle, inputAddresses, namedParts, namedText, signedParts } from "@/names";

import { testWallet } from "@/test/wallet";

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC = "BRjpCHtyQLNCo8gqRUr8jtdAj5AjPYQaoqbvcZiHok1k";
// biome-ignore lint/security/noSecrets: a public devnet address.
const UNNAMED = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";

const wallet = testWallet({ offered: OFFERED });

describe("displayTitle", () => {
  it("writes one hour in the singular, and joins the steps", () => {
    const delay = (hours: number) => `Set the loosening delay of scope Main to ${hours} hours`;

    expect(displayTitle([delay(1), delay(21)])).toBe(
      "Set the loosening delay of scope Main to 1 hour; Set the loosening delay of scope Main to 21 hours"
    );
  });
});

describe("namedText", () => {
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

describe("an amount from an earlier step", () => {
  it("reads as words in a display and in a guarantee", () => {
    const shown = (text: string) => namedText(text, wallet);

    expect(shown("transfer {step 1 received} SOL to bob")).toBe(
      "transfer all of step 1's SOL to bob"
    );
    expect(shown("add {step 2 receivedB} of SOL")).toBe("add all of step 2's SOL");
    expect(shown("At most the SOL of {step 1 received} leaves bob")).toBe(
      "At most all of step 1's SOL leaves bob"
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

describe("signedParts", () => {
  it("names an address in a history row only as the signed text did", () => {
    const book = [{ name: "USDC", address: USDC_MINT, kind: "mint" }];
    const display = `Label ${USDC_MINT.slice(0, 4)}…${USDC_MINT.slice(-4)} as USDC`;
    const today = testWallet({ book, offered: OFFERED });
    const shown = (parts: ReturnType<typeof signedParts>) =>
      parts.map((part) => (part.kind === "text" ? part.text : part.name.kind)).join("");

    expect(namedText(display, today, [], [USDC_MINT])).toBe("Label USDC as USDC");
    expect(shown(signedParts(display, [USDC_MINT]))).toBe("Label unnamed as USDC");
  });
});
