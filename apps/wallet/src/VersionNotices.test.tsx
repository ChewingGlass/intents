// @vitest-environment jsdom

import type { HeldBackVersion } from "@intents/client/service-types";
import { act, cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Planned } from "@/devnet/intent";
import { renderScopePage } from "@/test/scope-page";

const calls = vi.hoisted(() => ({ plan: vi.fn(), land: vi.fn() }));

vi.mock("@/devnet/chain-clock", () => ({
  chainNowMs: () => Date.now(),
  refreshChainClock: async () => undefined,
}));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: {
      address: "Vector",
      vault: "Vau1t11111111111111111111111111111111111111",
      index: 0,
      scope: { kind: "own", address: "Scope" },
    },
    wallets: [],
  }),
}));
vi.mock("@/devnet/governing-scope", async () => {
  const { OWN_SCOPE } = await import("@/test/scope-view");
  return { useGoverningScope: () => ({ kind: "own", own: { ...OWN_SCOPE, loosenDelayHours: 1 } }) };
});
vi.mock("@/devnet/scope-change", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-change")>()),
  usePendingChange: () => ({ digest: "digest", recordedAt: Date.now() / 1000 - 3600 - 120 }),
  waitingChangeOf: () => ({
    display: "Allow everything from ore.com",
    intents: [],
    added: ["org:ore.com"],
  }),
}));
vi.mock("@/devnet/catalog", async () => {
  const { CATALOG } = await import("@/test/catalog");
  return { useCatalog: () => ({ data: CATALOG }) };
});
vi.mock("@/devnet/queries", async (original) => ({
  ...(await original<typeof import("@/devnet/queries")>()),
  useRentExemption: () => ({ data: 3_000_000n }),
}));
vi.mock("@/devnet/scope-limits", () => ({
  limitTexts: async () => [],
  readEntryLimits: async () => [],
}));
vi.mock("@/devnet/version-age", async (original) => ({
  ...(await original<typeof import("@/devnet/version-age")>()),
  useSlotTime: () => ({ secondsPerSlot: 0.2 }),
}));
vi.mock("@/devnet/scope-edit", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-edit")>()),
  planScopeAction: (...input: unknown[]) => calls.plan(...input),
  landScopeAction: (...input: unknown[]) => calls.land(...input),
}));
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

const WIDEN = "solana.org/intents.scope.widen";

const HELD_BACK: HeldBackVersion = {
  document: "solana.org/scope.widen",
  used: "1.0.0",
  newer: "1.1.0",
  secondsLeft: 200,
  minimumSeconds: 172_800,
};

function planned(heldBack: HeldBackVersion[], version: string): Planned {
  const issuedAt = Date.now() / 1000;

  return {
    text: {
      text: "Add org:ore.com",
      display: ["Add org:ore.com"],
      guarantees: [[]],
      keptOutputs: [],
    },
    preview: {
      alsoRuns: [],
      measuredMints: [],
      heldBack,
      implementations: [`${WIDEN}@${version}`],
      builders: [],
    },
    serviceChosen: { issuedAt, expiresAt: issuedAt + 300, relayLamports: null },
  } as unknown as Planned;
}

/// The waiting change, whose review holds its own Sign button beside the page's bar.
const review = () => within(screen.getByRole("region", { name: "Waiting change" }));

/// Opens the review of the waiting change, which signs its recorded intents again.
async function openReview() {
  renderScopePage();
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));
  fireEvent.click(screen.getByRole("button", { name: "Finish the change" }));
}

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));
const HELD_BACK_TEXT =
  "A newer version of solana.org/scope.widen exists. This bunker waits 2 days before it uses a new version.";

beforeEach(() => {
  localStorage.clear();
  calls.plan.mockReset();
  calls.land.mockReset();
});

afterEach(cleanup);

describe("the version notices of a review", () => {
  it("say that a newer version is held back, and say it again when the transaction fails", async () => {
    calls.plan.mockResolvedValue(planned([HELD_BACK], "1.0.0"));
    calls.land.mockRejectedValue(new Error("devnet refused it"));
    await openReview();
    await settle();

    expect(screen.getByText(HELD_BACK_TEXT)).toBeTruthy();

    fireEvent.click(review().getByRole("button", { name: "Sign" }));
    await settle();

    expect(screen.getByText(/The change failed/)).toBeTruthy();
    expect(screen.getByText(HELD_BACK_TEXT)).toBeTruthy();
  });

  it("say nothing of a version the first time, and name the change after a signature", async () => {
    calls.plan.mockResolvedValue(planned([], "1.0.0"));
    calls.land.mockResolvedValue("Signature");
    await openReview();
    await settle();

    expect(screen.queryByText(/since you last signed it/)).toBeNull();

    fireEvent.click(review().getByRole("button", { name: "Sign" }));
    await settle();
    cleanup();
    calls.plan.mockResolvedValue(planned([], "1.1.0"));
    await openReview();
    await settle();

    expect(
      screen.getByText(`${WIDEN} changed from 1.0.0 to 1.1.0 since you last signed it.`)
    ).toBeTruthy();
    expect(screen.getByRole("link", { name: "View changes" }).getAttribute("href")).toBe(
      "http://localhost:5181/#diff=implementation/solana.org%2Fintents.scope.widen/1.0.0...1.1.0"
    );
  });
});
