// @vitest-environment jsdom

import type { CommandContext } from "@intents/command/context";
import type { Parsed } from "@intents/command/parse";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { DevnetError } from "@/devnet/errors";
import type { Planned } from "@/devnet/intent";
import { useFlow } from "@/Flow";

const NOW_MS = Date.parse("2026-12-15T10:00:00Z");
const VALID_SECONDS = 300;

const calls = vi.hoisted(() => ({ prepare: vi.fn(), plan: vi.fn(), sign: vi.fn() }));

const CHAIN_BEHIND_SECONDS = 60;

vi.mock("@/devnet/chain-clock", () => ({
  chainNowMs: () => Date.now() - CHAIN_BEHIND_SECONDS * 1000,
  refreshChainClock: async () => undefined,
}));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: { address: "Vector", vault: "Vault" },
  }),
}));
vi.mock("@intents/command/problems", () => ({ checked: () => ({}), isComplete: () => true }));
vi.mock("@intents/command/quotes", async (original) => ({
  ...(await original<typeof import("@intents/command/quotes")>()),
  commandQuoteKey: () => "quotes",
}));
vi.mock("@intents/command/lookups", async (original) => ({
  ...(await original<typeof import("@intents/command/lookups")>()),
  lookupKey: () => "lookups",
}));
vi.mock("@intents/command/probes", async (original) => ({
  ...(await original<typeof import("@intents/command/probes")>()),
  probeKey: () => "probes",
}));
vi.mock("@intents/command/fill/quote-reads", () => ({
  quotesWanted: () => false,
  quotedFit: () => undefined,
  quotesOf: vi.fn(),
}));
vi.mock("@intents/command/fill/lookup-reads", () => ({
  lookupsWanted: () => false,
  lookupsOf: vi.fn(),
}));
vi.mock("@intents/command/fill/probe-reads", () => ({
  probesWanted: () => false,
  probesOf: vi.fn(),
}));
vi.mock("@intents/command/fill/fit", async (original) => ({
  ...(await original<typeof import("@intents/command/fill/fit")>()),
  needsFit: () => false,
}));
vi.mock("@intents/command/fill/prepare", () => ({
  prepare: (...input: unknown[]) => calls.prepare(...input),
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: (...input: unknown[]) => calls.plan(...input),
  signPlanned: (...input: unknown[]) => calls.sign(...input),
  run: vi.fn(),
}));
vi.mock("@/devnet/book-change", () => ({
  bookFingerprint: () => "book",
  sendingSignedWithBook: (_vault: string, _book: string, send: () => unknown) => send(),
}));
vi.mock("@/devnet/queries", () => ({ useDebounced: <T,>(value: T) => value }));

const parsed = {
  action: { id: "swap", definition: null, phrase: { options: [] } },
  values: { amount: "1" },
  nested: null,
  acting: { address: "Vault", holdings: [] },
} as unknown as Parsed;
const context = { wallet: { book: [] } } as unknown as CommandContext;

function plannedWith(line: string): Planned {
  const issuedAt = Date.now() / 1000 - CHAIN_BEHIND_SECONDS;
  return {
    text: { text: line, display: [line], guarantees: [[]], keptOutputs: [] },
    preview: { alsoRuns: [], measuredMints: [], heldBack: [], implementations: [], builders: [] },
    intents: [{ inputs: {} }],
    serviceChosen: { issuedAt, expiresAt: issuedAt + VALID_SECONDS, relayLamports: null },
  } as unknown as Planned;
}

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));
const elapse = (seconds: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(seconds * 1000);
  });

function mounted() {
  const client = new QueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return renderHook(() => useFlow(parsed, context, [], () => undefined), { wrapper });
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW_MS, toFake: ["Date", "setInterval", "clearInterval"] });
  for (const call of Object.values(calls)) call.mockReset();
  calls.prepare.mockResolvedValue({
    kind: "ready",
    matches: new Map(),
    prepared: { intent: { id: "intent" }, newKeys: [], decimals: new Map(), matched: {} },
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("the command bar's flow when the preview expires", () => {
  it("stops signing at expiry, then prepares the same command again on refresh", async () => {
    const lines = ["Swap 1 SOL, minimum 10 USDC", "Swap 1 SOL, minimum 9 USDC"];
    calls.plan.mockImplementation(async () =>
      plannedWith(lines[calls.plan.mock.calls.length - 1] ?? "")
    );
    const flow = mounted();
    await settle();

    expect(flow.result.current.validity?.kind).toBe("fresh");

    await elapse(VALID_SECONDS + 1);

    expect(flow.result.current.validity).toEqual({ kind: "expired", late: false });
    let started = true;
    act(() => {
      started = flow.result.current.sign();
    });
    expect(started).toBe(false);
    expect(calls.sign).not.toHaveBeenCalled();

    act(() => flow.result.current.refresh());
    await settle();

    expect(calls.prepare).toHaveBeenCalledTimes(2);
    expect(calls.prepare.mock.calls[1]?.[0]).toBe(calls.prepare.mock.calls[0]?.[0]);
    expect(flow.result.current.validity?.kind).toBe("fresh");
    expect(flow.result.current.changes).toEqual(["Swap 1 SOL, minimum 9 USDC"]);
    expect(calls.sign).not.toHaveBeenCalled();
  });

  it("keeps the preview and reports a late signature as expired", async () => {
    calls.plan.mockImplementation(async () => plannedWith("Swap 1 SOL"));
    calls.sign.mockRejectedValue(new DevnetError({ kind: "previewExpired", signed: true }));
    const flow = mounted();
    await settle();

    act(() => {
      flow.result.current.sign();
    });
    await settle();

    expect(flow.result.current.preview.kind).toBe("ready");
    expect(flow.result.current.validity).toEqual({ kind: "expired", late: true });
  });

  it("keeps the preview when the owner's wallet refuses to sign, and signs it on the next try", async () => {
    calls.plan.mockImplementation(async () => plannedWith("Swap 1 SOL"));
    calls.sign.mockRejectedValueOnce(new Error("The wallet refused."));
    const flow = mounted();
    await settle();

    act(() => {
      flow.result.current.sign();
    });
    await settle();

    expect(flow.result.current.preview.kind).toBe("ready");
    expect(flow.result.current.signingFailure).toContain("The wallet refused.");

    let started = false;
    act(() => {
      started = flow.result.current.sign();
    });
    expect(started).toBe(true);
  });
});
