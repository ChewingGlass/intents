// @vitest-environment jsdom

import { act, cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { DevnetError } from "@/devnet/errors";
import type { Planned } from "@/devnet/intent";
import { renderScopePage } from "@/test/scope-page";

const NOW_MS = Date.parse("2026-12-15T10:00:00Z");
const VALID_SECONDS = 300;

const calls = vi.hoisted(() => ({ plan: vi.fn(), land: vi.fn() }));

const CHAIN_BEHIND_SECONDS = 60;

vi.mock("@/devnet/chain-clock", () => ({
  chainNowMs: () => Date.now() - CHAIN_BEHIND_SECONDS * 1000,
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
vi.mock("@/devnet/scope-edit", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-edit")>()),
  planScopeAction: (...input: unknown[]) => calls.plan(...input),
  landScopeAction: (...input: unknown[]) => calls.land(...input),
}));
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

/// A planned text that stays valid for `seconds` from the faked clock.
function plannedFor(seconds: number, line: string): Planned {
  const issuedAt = Date.now() / 1000 - CHAIN_BEHIND_SECONDS;
  return {
    text: { text: `${line}\nValid: soon`, display: [line], guarantees: [[]], keptOutputs: [] },
    preview: { alsoRuns: [], measuredMints: [], heldBack: [], implementations: [], builders: [] },
    serviceChosen: { issuedAt, expiresAt: issuedAt + seconds, relayLamports: null },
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

/// Lets the query client deliver its answers. Only `Date` and the intervals are faked, so its
/// timeouts run.
const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));
const elapse = (seconds: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(seconds * 1000);
  });

beforeEach(() => {
  vi.useFakeTimers({ now: NOW_MS, toFake: ["Date", "setInterval", "clearInterval"] });
  calls.plan.mockReset();
  calls.land.mockReset();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("the scope review when the preview expires", () => {
  it("counts down, then offers a refresh that prepares the same change again", async () => {
    const lines = ["Add org:ore.com, age 1", "Add org:ore.com, age 2"];
    calls.plan.mockImplementation(async () =>
      plannedFor(VALID_SECONDS, lines[calls.plan.mock.calls.length - 1] ?? "")
    );
    await openReview();
    await settle();

    expect(screen.getByText("Valid for 5:00")).toBeTruthy();
    expect((review().getByRole("button", { name: "Sign" }) as HTMLButtonElement).disabled).toBe(
      false
    );

    await elapse(VALID_SECONDS + 1);

    expect(screen.getByText("This preview expired. Refresh to get a new one.")).toBeTruthy();
    expect(review().queryByRole("button", { name: "Sign" })).toBeNull();
    const firstAction = calls.plan.mock.calls[0]?.[1];

    fireEvent.click(screen.getByRole("button", { name: "Refresh preview" }));
    await settle();

    expect(calls.plan).toHaveBeenCalledTimes(2);
    expect(calls.plan.mock.calls[1]?.[1]).toEqual(firstAction);
    expect(calls.land).not.toHaveBeenCalled();
    expect(screen.getAllByText("Add org:ore.com, age 2", { exact: false }).length).toBeGreaterThan(
      0
    );
    expect(screen.getByText("Changed in this preview")).toBeTruthy();
    expect(review().getByRole("button", { name: "Sign" })).toBeTruthy();
  });

  it("refuses a late signature, explains it, and offers the refresh", async () => {
    calls.plan.mockResolvedValue(plannedFor(VALID_SECONDS, "Add org:ore.com"));
    calls.land.mockRejectedValue(new DevnetError({ kind: "previewExpired", signed: true }));
    await openReview();
    await settle();

    fireEvent.click(review().getByRole("button", { name: "Sign" }));
    await settle();

    expect(screen.getByText(/expired while you were signing/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Refresh preview" })).toBeTruthy();
    expect(review().queryByRole("button", { name: "Sign" })).toBeNull();
  });

  it("shows the one-way warning above the text that the owner signs", async () => {
    const oneWay = {
      bunker: "Bunker 0",
      outcome: {
        kind: "oneWay",
        lost: ["Change its scope in any way."],
        still: [{ label: "Can still send", answer: "yes, to anyone" }],
        handovers: [],
      },
    };
    calls.plan.mockResolvedValue({ ...plannedFor(VALID_SECONDS, "Freeze"), oneWay });
    await openReview();
    await settle();

    const warning = screen.getByText("This cannot be undone");
    const text = screen.getByText(/Valid: soon/);

    expect(warning.compareDocumentPosition(text) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText("Change its scope in any way.")).toBeTruthy();
  });
});
