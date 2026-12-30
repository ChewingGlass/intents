// @vitest-environment jsdom

import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { ScopeView } from "@/devnet/scope";
import { PendingScopeChange } from "@/ScopeChange";
import { installDomStubs } from "@/test/dom";

const NOW_MS = Date.parse("2026-12-15T10:00:00Z");
const SECONDS_TO_READY = 5;
const HOUR_SECONDS = 3600;

vi.mock("@/devnet/chain-clock", () => ({
  chainNowMs: () => Date.now(),
  refreshChainClock: async () => undefined,
}));
vi.mock("@/devnet/scope-change", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-change")>()),
  usePendingChange: () => ({
    digest: "digest",
    recordedAt: NOW_MS / 1000 - HOUR_SECONDS + SECONDS_TO_READY,
  }),
  waitingChangeOf: () => ({
    display: "Expire signed messages after 600 seconds",
    intents: [],
    added: [],
  }),
}));

const SCOPE: ScopeView = {
  address: "Scope",
  lock: "editable",
  authority: "Vau1t11111111111111111111111111111111111111",
  kind: "own",
  creator: "Vau1t11111111111111111111111111111111111111",
  maximumAge: 300,
  loosenDelayHours: 1,
  minimumVersionAgeSeconds: 0n,
  minimumBuilderAgeSlots: 0n,
  follows: null,
  guards: [],
  rules: [],
  restrictions: [],
};

beforeEach(() => {
  installDomStubs();
  vi.useFakeTimers({ now: NOW_MS });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("offers to finish the change when the delay ends while the page is open", () => {
  render(
    <PendingScopeChange
      scope={SCOPE}
      disabled={false}
      onFinish={() => undefined}
      onCancel={() => undefined}
      review={null}
    />
  );
  expect(screen.queryByText("Finish the change")).toBeNull();

  act(() => void vi.advanceTimersByTime((SECONDS_TO_READY + 1) * 1000));

  expect(screen.getByText("Finish the change")).toBeTruthy();
});
