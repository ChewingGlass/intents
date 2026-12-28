// @vitest-environment jsdom

import type { HeldBackVersion } from "@intents/client/service-types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Planned } from "@/devnet/intent";
import type { ScopeView } from "@/devnet/scope";
import { ScopePage } from "@/Scope";
import { installDomStubs } from "@/test/dom";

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
vi.mock("@/devnet/scope", async (original) => ({
  ...(await original<typeof import("@/devnet/scope")>()),
  useScope: (): ScopeView => ({
    address: "Scope",
    lock: "editable",
    authority: "Vau1t11111111111111111111111111111111111111",
    maximumAge: 300,
    loosenDelayHours: 0,
    minimumVersionAgeSeconds: 0n,
    minimumBuilderAgeSlots: 0n,
    follows: null,
    guards: [],
    rules: [{ rule: "org:solana.org", limits: [] }],
  }),
}));
vi.mock("@/devnet/scope-limits", () => ({ limitTexts: async () => [] }));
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

const WIDEN = "chewing.glass/intents.scope.widen";

const HELD_BACK: HeldBackVersion = {
  document: "chewing.glass/scope.widen",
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
    },
    serviceChosen: { issuedAt, expiresAt: issuedAt + 300, relayLamports: null },
  } as unknown as Planned;
}

function openReview() {
  installDomStubs();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ScopePage
        sources={{ listed: [], enabled: [], onEnabled: () => undefined }}
        onLanded={() => undefined}
        onOpened={() => undefined}
      />
    </QueryClientProvider>
  );
  fireEvent.change(screen.getByLabelText("Add rules"), { target: { value: "org:ore.com" } });
  fireEvent.click(screen.getByRole("button", { name: "Review the change" }));
}

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));
const HELD_BACK_TEXT =
  "A newer version of chewing.glass/scope.widen exists. This bunker waits 2 days before it uses a new version.";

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
    openReview();
    await settle();

    expect(screen.getByText(HELD_BACK_TEXT)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Sign" }));
    await settle();

    expect(screen.getByText(/The scope change failed/)).toBeTruthy();
    expect(screen.getByText(HELD_BACK_TEXT)).toBeTruthy();
  });

  it("say nothing of a version the first time, and name the change after a signature", async () => {
    calls.plan.mockResolvedValue(planned([], "1.0.0"));
    calls.land.mockResolvedValue("Signature");
    openReview();
    await settle();

    expect(screen.queryByText(/since you last signed it/)).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Sign" }));
    await settle();
    cleanup();
    calls.plan.mockResolvedValue(planned([], "1.1.0"));
    openReview();
    await settle();

    expect(
      screen.getByText(`${WIDEN} changed from 1.0.0 to 1.1.0 since you last signed it.`)
    ).toBeTruthy();
  });
});
