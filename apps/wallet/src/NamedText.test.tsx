// @vitest-environment jsdom

import { OFFERED } from "@intents/command/test/definitions";
import { BOB } from "@intents/command/test/wallet";
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { NamedText, NamedTitle } from "@/NamedText";
import { namedParts } from "@/names";
import { testWallet } from "@/test/wallet";

// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_LEND_SOL = "5qTRnm1VKGmNsjfcVB2ShScM2Rez3NjjfrXyh7hSYYiY";
const DEPOSIT = "Deposit 0.01 SOL into 5qTR…YYiY";
const wallet = testWallet({ offered: OFFERED });

afterEach(cleanup);

describe("NamedTitle", () => {
  it("reads as one sentence, and shows a suggested name's address on hover", () => {
    const parts = namedParts(DEPOSIT, wallet, [], [KAMINO_LEND_SOL]);
    const { container } = render(<NamedTitle parts={parts} />);

    expect(container.textContent).toBe("Deposit 0.01 SOL into Kamino Lend SOL");
    expect(container.querySelector(`[title="${KAMINO_LEND_SOL}"]`)?.textContent).toBe(
      "Kamino Lend SOL"
    );
    expect(container.querySelector("button")).toBeNull();
  });

  it("writes a label of the book as the text does", () => {
    const parts = namedParts(`Send 1 SOL to ${BOB}`, wallet);
    const title = render(<NamedTitle parts={parts} />).container.textContent;
    cleanup();

    expect(title).toBe(render(<NamedText parts={parts} />).container.textContent);
    expect(title).toBe("Send 1 SOL to bob");
  });
});
