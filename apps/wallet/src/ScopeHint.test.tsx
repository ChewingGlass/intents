// @vitest-environment jsdom

import type { InterfaceDefinition } from "@intents/client/service";
import type { CommandContext } from "@intents/command/context";
import { NO_LOOKUPS } from "@intents/command/lookups";
import { actionsIn } from "@intents/command/model/actions";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { takeAllowRequest } from "@/devnet/allow-request";
import { savedPicks } from "@/devnet/publisher-picks";
import { NotAllowedHint, PublisherTie } from "@/ScopeHint";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

const definition = (id: string, display: string): InterfaceDefinition => ({
  id,
  version: "1.0.0",
  inputs: [{ name: "to", type: "address" }],
  outputs: [],
  display,
  postConditions: [],
});

const STAKE = vi.hoisted(() => ({
  id: "ore.com/stake.delegate",
  version: "1.0.0",
  inputs: [{ name: "to", type: "address" }],
  outputs: [],
  display: "Stake {inputs.to}",
  postConditions: [],
}));

vi.mock("@/devnet/offered", () => ({
  blockedOffer: async () => ({
    offered: {
      definitions: new Map([[STAKE.id, STAKE]]),
      implementations: new Map([
        [STAKE.id, [{ id: "ore.com/stakeProgram.delegate", version: "1.0.0" }]],
      ]),
      lists: new Map(),
      organizations: ["ore.com"],
    },
    publishers: new Map([[STAKE.id, ["ore.com"]]]),
    denied: new Set<string>(),
  }),
}));

const wallet = testWallet();

function contextWith(definitions: InterfaceDefinition[]): CommandContext<typeof wallet> {
  return {
    wallet,
    offered: {
      definitions: new Map(definitions.map((one) => [one.id, one])),
      implementations: new Map(
        definitions.map((one) => [one.id, [{ id: `${one.id}.impl`, version: "1.0.0" }]])
      ),
      lists: new Map(),
      organizations: [],
    },
    scope: { kind: "wallet" },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };
}

const renderIn = (node: ReactNode) => {
  installDomStubs();
  render(<QueryClientProvider client={new QueryClient()}>{node}</QueryClientProvider>);
};

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));

beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe("the command bar's scope hint", () => {
  it("names the publisher of an action that the scope lacks and opens its allow", async () => {
    renderIn(<NotAllowedHint text="stake" context={contextWith([])} />);
    await settle();

    expect(screen.getByText(/comes from ore.com, which your bunker does not allow/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Allow ore.com" }));

    expect(location.hash).toBe("#scope");
    expect(takeAllowRequest()).toBe("org:ore.com");
  });

  it("says that no action matches words that no publisher offers", async () => {
    renderIn(<NotAllowedHint text="zzzz" context={contextWith([])} />);
    await settle();

    expect(screen.getByText("No action matches this.")).toBeTruthy();
  });

  it("stays away while the box is empty or the words start an allowed action", async () => {
    renderIn(<NotAllowedHint text="" context={contextWith([])} />);
    renderIn(<NotAllowedHint text="sta" context={contextWith([STAKE])} />);
    await settle();

    expect(screen.queryByRole("status")).toBeNull();
  });
});

describe("the tie between two allowed publishers", () => {
  const ours = definition("chewing.glass/token.transfer", "Send to {inputs.to}");
  const theirs = definition("team.test/token.transfer", "Send to {inputs.to}");

  it("asks which publisher the bunker uses, and keeps the pick for this bunker", () => {
    const context = contextWith([ours, theirs]);
    const [action] = actionsIn(context.offered, "wallet");
    if (action === undefined) throw new Error("no action");

    renderIn(<PublisherTie action={action} context={context} />);
    expect(screen.getByText(/both offer “send to”/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "team.test" }));

    expect(savedPicks(wallet.vault)).toEqual(["team.test", "chewing.glass"]);
    expect(screen.queryByText(/both offer/)).toBeNull();
  });
});
