// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import type { WalletState } from "@/data";
import type { GuardSchedule, ReadAction } from "@/model/guard-schedule";
import { WaitingActions } from "@/WaitingActions";

const NOW = 1_000_000;
const HOUR = 3600;

const state = vi.hoisted(() => ({
  schedule: null as GuardSchedule | null,
  actions: new Map<string, ReadAction>(),
}));

vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    wallet: { address: "Vector", vault: "Vault", index: 0, scope: { kind: "own", address: "Own" } },
  }),
}));
vi.mock("@/devnet/guard-schedule", () => ({ useGuardSchedule: () => ({ data: state.schedule }) }));
vi.mock("@/devnet/scheduled-actions", () => ({
  useScheduledActions: () => ({ data: state.actions }),
}));
vi.mock("@/devnet/scope", () => ({
  readScope: async () => ({ address: "Own", loosenDelayHours: 0 }),
  scopeKey: (address: string) => ["scope", address],
}));
vi.mock("@/devnet/use-chain-now", () => ({ useChainNowMs: () => NOW * 1000 }));
vi.mock("@/devnet/scope-edit", () => ({ planScopeAction: vi.fn(), landScopeAction: vi.fn() }));
vi.mock("@/TextReview", () => ({
  TextReview: (props: { queryKey: readonly string[] }) => (
    <output aria-label="Review">{props.queryKey[2]}</output>
  ),
}));

afterEach(cleanup);

const intent = {
  interface: "solana.org/labels.add@1.2.0",
  implementation: "solana.org/intents.labels.add@1.1.5",
  inputs: { label: "Alice" },
};

const wallet = {
  vault: "Vault",
  holdings: [],
  offered: { definitions: new Map([["solana.org/guard.cancelSchedule", {}]]) },
} as unknown as WalletState;

const schedule = (entries: GuardSchedule["entries"]): GuardSchedule => ({
  scope: "Own",
  timings: [{ interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0 }],
  entries,
  cooldowns: [],
});

const shown = () =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <WaitingActions wallet={wallet} onLanded={() => {}} />
    </QueryClientProvider>
  );

it("runs a ready action and cancels it by the action itself", () => {
  state.schedule = schedule([{ action: "AAEC", at: NOW - HOUR }]);
  state.actions = new Map([["AAEC", { intent, interfaceKey: "labels" }]]);
  shown();

  const list = screen.getByRole("list", { name: "Waiting" });
  expect(list.textContent).toContain("Ready. It runs when you sign it.");
  expect(within(list).getByRole("button", { name: "Run" })).toBeDefined();

  fireEvent.click(within(list).getByRole("button", { name: "Cancel" }));
  const review = JSON.parse(screen.getByRole("status", { name: "Review" }).textContent ?? "");
  expect(review.intents).toEqual([
    {
      interface: "solana.org/guard.cancelSchedule@^1",
      implementation: "solana.org/intents.guard.cancelSchedule@^1",
      inputs: { authority: "Vault", scope: "Own", wallet: "Vault", action: intent },
    },
  ]);
});

it("says when a waiting action is ready, with no end", () => {
  state.schedule = schedule([{ action: "AAEC", at: NOW - 60 }]);
  state.actions = new Map([["AAEC", { intent, interfaceKey: "labels" }]]);
  shown();

  const list = screen.getByRole("list", { name: "Waiting" });
  expect(list.textContent).toMatch(/Ready at /);
  expect(list.textContent).not.toMatch(/until/);
  expect(within(list).queryByRole("button", { name: "Run" })).toBeNull();
});

it("warns of an action that the page cannot read, and offers no button", () => {
  state.schedule = schedule([{ action: "AAEC", at: NOW - HOUR }]);
  state.actions = new Map([["AAEC", "unreadable"]]);
  shown();

  const list = screen.getByRole("list", { name: "Waiting" });
  expect(list.textContent).toContain("A scheduled action that this wallet cannot read");
  expect(list.textContent).toContain("If you did not schedule it, remove the delay or the guard.");
  expect(within(list).queryAllByRole("button")).toEqual([]);
});

it("shows nothing when no action waits", () => {
  state.schedule = schedule([]);
  state.actions = new Map();
  const { container } = shown();

  expect(container.innerHTML).toBe("");
});
