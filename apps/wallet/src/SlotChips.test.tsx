import type { CommandContext } from "@intents/command/context";
import { parse } from "@intents/command/parse";
import { commandQuoteKey, NO_QUOTES, type Quotes } from "@intents/command/quotes";
import { SWAP_1X_OFFERED, testContext } from "@intents/command/test/definitions";
import { wordsOf } from "@intents/command/words";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { WalletState } from "@/data";
import type { Flow } from "@/Flow";
import { SlotChips } from "@/SlotChips";
import { testWallet } from "@/test/wallet";

const SWAP = "swap 0.001 sol for devusdc pool orca sol/devusdc";

const FLOW: Flow = {
  phase: "draft",
  preview: { kind: "incomplete" },
  matches: new Map(),
  fit: null,
  quotes: NO_QUOTES,
  lookups: { command: "", state: { kind: "found", outputs: new Map() } },
  probes: null,
  signature: undefined,
  signingFailure: null,
  validity: null,
  changes: null,
  refresh: () => undefined,
  sign: () => false,
  reset: () => undefined,
};

function chips(answered: boolean): string {
  const base = testContext({}, { kind: "wallet" }, new Map(), [], SWAP_1X_OFFERED);
  const wallet = testWallet({ offered: SWAP_1X_OFFERED });
  const parsed = parse(wordsOf(SWAP), { ...base, wallet });
  const quotes: Quotes = answered
    ? {
        command: commandQuoteKey(parsed),
        inputs: new Map([["minOut", { kind: "failed", message: "the pool is empty" }]]),
      }
    : NO_QUOTES;
  const context: CommandContext<WalletState> = {
    ...base,
    quotes,
    wallet,
  };

  return renderToStaticMarkup(
    <SlotChips
      parsed={parsed}
      context={context}
      flow={FLOW}
      stepNumber={null}
      active={null}
      route={null}
      onPlace={() => undefined}
      onJump={() => undefined}
    />
  );
}

describe("an input that a read fills", () => {
  it("shows a spinner with its name while the read is pending", () => {
    const markup = chips(false);

    expect(markup).toContain('aria-busy="true"');
    expect(markup).toContain("min out");
  });

  it("leaves the pending state once the read answers, and a failure shows as a problem", () => {
    const markup = chips(true);

    expect(markup).not.toContain("aria-busy");
    expect(markup).toContain("No quote: the pool is empty");
  });
});
