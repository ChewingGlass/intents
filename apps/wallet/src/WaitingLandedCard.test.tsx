// @vitest-environment jsdom

import type { Holding } from "@intents/command/model/holdings";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";

import type { WalletState } from "@/data";
import { SOL_MINT } from "@/tokens";
import { WaitingLandedCard } from "@/WaitingLandedCard";

afterEach(cleanup);

const sol = (units: string): Holding[] => [
  { mint: SOL_MINT, symbol: "SOL", name: "Solana", decimals: 9, amount: 0, units },
];
const landing = {
  title: "Cancelled: Send 0.002 SOL to solflare-main",
  cancelsSchedule: true,
  signature: "3UwgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAtpH2",
  before: sol("32256950"),
  text: "cancel the schedule\n\nRelay: 0.000005 SOL to A3oZgzSpuCm6sKnGWpURQc8vLdxrWGmWRVg4S9cVhWPx\n",
};
const walletWith = (holdings: Holding[]) =>
  ({ holdings, book: [], multisigs: [] }) as unknown as WalletState;

it("says what the cancel removed and how much rent came back", () => {
  render(<WaitingLandedCard landing={landing} wallet={walletWith(sol("32831325"))} />);

  const card = screen.getByRole("region", { name: "Waiting action landed" });
  expect(card.textContent).toContain("Cancelled: Send 0.002 SOL to solflare-main");
  expect(card.textContent).toContain("The schedule's rent came back: 0.000579375 SOL.");
});

it("says the rent comes back before the refresh shows it", () => {
  render(<WaitingLandedCard landing={landing} wallet={walletWith(sol("32256950"))} />);

  expect(screen.getByRole("region").textContent).toContain(
    "The schedule's rent comes back to this bunker."
  );
});
