// @vitest-environment jsdom

import { base58 } from "@intents/client/encoding";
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
  offered: {
    definitions: new Map([
      ["solana.org/guard.cancelSchedule", {}],
      ["solana.org/guard.cancelByVersion", {}],
    ]),
  },
} as unknown as WalletState;

const schedule = (entries: GuardSchedule["entries"], guarded = true): GuardSchedule => ({
  scope: "Own",
  guarded,
  timings: [{ interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0, delaySince: 0 }],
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
  expect(within(list).queryByRole("button", { name: "Run" })).toBeNull();
  expect(review.intents).toEqual([
    {
      interface: "solana.org/guard.cancelSchedule@^1",
      implementation: "solana.org/intents.guard.cancelSchedule@^2",
      inputs: { authority: "Vault", scope: "Own", wallet: "Vault", action: intent },
    },
  ]);
});

it("counts down the wait of an action in words, with the clock time on hover, and no end", () => {
  state.schedule = schedule([{ action: "AAEC", at: NOW - 60 }]);
  state.actions = new Map([["AAEC", { intent, interfaceKey: "labels" }]]);
  shown();

  const list = screen.getByRole("list", { name: "Waiting" });
  const detail = within(list).getByText("Ready in 59 minutes.");
  expect(detail.getAttribute("title")).toMatch(/^Ready at /);
  expect(list.textContent).not.toMatch(/until/);
  expect(within(list).queryByRole("button", { name: "Run" })).toBeNull();
});

/// The base64 of an action whose interface version is 32 bytes of 1 and implementation version 32 bytes of 2.
const UNREAD = btoa(String.fromCharCode(...new Array(32).fill(1), ...new Array(32).fill(2), 7));

it("warns of an action that the page cannot read, and cancels it by its versions", () => {
  state.schedule = schedule([{ action: UNREAD, at: NOW - HOUR }]);
  state.actions = new Map([[UNREAD, "unreadable"]]);
  shown();

  const list = screen.getByRole("list", { name: "Waiting" });
  expect(list.textContent).toContain("A scheduled action that this wallet cannot read");
  expect(list.textContent).toContain("Cancel removes every waiting action of its versions.");
  expect(within(list).queryByRole("button", { name: "Run" })).toBeNull();

  fireEvent.click(within(list).getByRole("button", { name: "Cancel" }));
  const review = JSON.parse(screen.getByRole("status", { name: "Review" }).textContent ?? "");
  expect(review.intents).toEqual([
    {
      interface: "solana.org/guard.cancelByVersion@^1",
      implementation: "solana.org/intents.guard.cancelByVersion@^1",
      inputs: {
        authority: "Vault",
        scope: "Own",
        wallet: "Vault",
        interfaceVersion: base58(new Uint8Array(32).fill(1)),
        implementationVersion: base58(new Uint8Array(32).fill(2)),
      },
    },
  ]);
});

it("shows the entries of a counter that no guard applies now, and says so", () => {
  state.schedule = schedule([{ action: "AAEC", at: NOW - HOUR }], false);
  state.actions = new Map([["AAEC", { intent, interfaceKey: "labels" }]]);
  shown();

  const section = screen.getByRole("region", { name: "Waiting" });
  expect(section.textContent).toContain(
    "No guard of this bunker's scope applies these waiting actions now."
  );
  expect(within(section).getByRole("button", { name: "Cancel" })).toBeDefined();
});

it("shows nothing when no action waits", () => {
  state.schedule = schedule([]);
  state.actions = new Map();
  const { container } = shown();

  expect(container.innerHTML).toBe("");
});

it("cancels an action whose text holds an own label by its versions, and offers no run", () => {
  const memo = { ...intent, inputs: { label: "my vault" } };
  state.schedule = schedule([{ action: UNREAD, at: NOW - HOUR }]);
  state.actions = new Map([[UNREAD, { intent: memo, interfaceKey: "labels" }]]);
  shown();

  const list = screen.getByRole("list", { name: "Waiting" });
  expect(list.textContent).toContain("so no text can show it and it cannot run");
  expect(within(list).queryByRole("button", { name: "Run" })).toBeNull();

  fireEvent.click(within(list).getByRole("button", { name: "Cancel" }));
  const review = JSON.parse(screen.getByRole("status", { name: "Review" }).textContent ?? "");
  expect(review.intents[0]?.interface).toBe("solana.org/guard.cancelByVersion@^1");
});
