// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { ScopeView } from "@/devnet/scope";
import { ScopePage } from "@/Scope";
import { installDomStubs } from "@/test/dom";

const VAULT = "Vau1t11111111111111111111111111111111111111";
const OTHER = "0ther1111111111111111111111111111111111111";

const FOLLOWED: ScopeView = {
  address: "Followed",
  lock: "editable",
  authority: OTHER,
  maximumAge: 300,
  loosenDelayHours: 0,
  minimumVersionAgeSeconds: 0n,
  minimumBuilderAgeSlots: 0n,
  follows: null,
  guards: [{ program: "Guard", config: "Config" }],
  rules: [{ rule: "org:followed.com", limits: [] }],
};

const state = vi.hoisted(() => ({
  authority: "",
  follows: null as string | null,
  minimumSeconds: 0n,
  minimumSlots: 0n,
  delayHours: 0,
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
    authority: state.authority,
    maximumAge: 300,
    loosenDelayHours: state.delayHours,
    minimumVersionAgeSeconds: state.minimumSeconds,
    minimumBuilderAgeSlots: state.minimumSlots,
    follows: state.follows,
    guards: [],
    rules: [{ rule: "org:solana.org", limits: [] }],
  }),
  readScope: async () => FOLLOWED,
}));
vi.mock("@/devnet/scope-guard", () => ({
  readGuardTexts: async () => ["At most 5 SOL leaves in 60 seconds."],
}));
vi.mock("@/devnet/guard-coverage", () => ({ unguardedIntentsOf: async () => [] }));
vi.mock("@/devnet/scope-limits", () => ({ limitTexts: async () => [] }));
vi.mock("@/devnet/version-age", async (original) => ({
  ...(await original<typeof import("@/devnet/version-age")>()),
  useSlotTime: () => ({ secondsPerSlot: 0.2 }),
}));
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

afterEach(() => {
  cleanup();
  state.follows = null;
  state.minimumSeconds = 0n;
  state.minimumSlots = 0n;
  state.delayHours = 0;
});

/// One day, and one day at the 200 ms a slot that the test's cluster measured.
const ONE_DAY = 86_400n;
const ONE_DAY_OF_SLOTS = 432_000n;

function waitOneDay() {
  state.minimumSeconds = ONE_DAY;
  state.minimumSlots = ONE_DAY_OF_SLOTS;
}

function renderPage() {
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
}

describe("the scope page", () => {
  it("offers the edit of an own scope, which can follow a shared scope", () => {
    state.authority = VAULT;
    renderPage();

    fireEvent.change(screen.getByLabelText("Add rules"), { target: { value: "org:ore.com" } });

    expect(
      (screen.getByRole("button", { name: "Review the change" }) as HTMLButtonElement).disabled
    ).toBe(false);
    expect(screen.getByLabelText("Followed scope")).toBeTruthy();
  });

  it("names the authority of a scope that another account governs and disables the edit", () => {
    state.authority = OTHER;
    renderPage();

    expect(screen.getByText(/cannot edit the scope/)).toBeTruthy();
    expect(screen.getByLabelText("Add rules").matches(":disabled")).toBe(true);
    expect(
      (screen.getByRole("button", { name: "Review the change" }) as HTMLButtonElement).disabled
    ).toBe(true);
  });

  it("shows the rules and the cap of the followed scope", async () => {
    state.authority = VAULT;
    state.follows = "Followed";
    renderPage();

    expect(await screen.findByText("org:followed.com")).toBeTruthy();
    expect(await screen.findByText("At most 5 SOL leaves in 60 seconds.")).toBeTruthy();
  });

  it("warns that the authority of a followed scope can change it", async () => {
    state.authority = VAULT;
    state.follows = "Followed";
    renderPage();

    expect(await screen.findByText(/can change the followed scope/)).toBeTruthy();
  });

  it("shows the wait of a version exactly and the wait of a builder update as an estimate", () => {
    state.authority = VAULT;
    waitOneDay();
    renderPage();

    expect(screen.getByText(/A new version waits 1 day before the bunker uses it/)).toBeTruthy();
    expect(screen.getByText(/A builder update waits 432000 slots, about 1 day/)).toBeTruthy();
    expect(screen.getByText(/Leave empty to keep 1 day/)).toBeTruthy();
  });

  it("sets a longer minimum at once, and holds a shorter one for the delay", () => {
    state.authority = VAULT;
    waitOneDay();
    state.delayHours = 24;
    renderPage();
    const review = () =>
      screen.getByRole("button", { name: "Review the change" }) as HTMLButtonElement;

    fireEvent.change(screen.getByLabelText("Minimum version age, days"), {
      target: { value: "2" },
    });
    expect(review().disabled).toBe(false);
    expect(screen.queryByText(/only starts this change/)).toBeNull();

    fireEvent.change(screen.getByLabelText("Minimum version age, days"), {
      target: { value: "0" },
    });
    fireEvent.change(screen.getByLabelText("Minimum version age, hours"), {
      target: { value: "6" },
    });
    expect(
      screen.getByText(
        /only starts this change: Wait 6 hours \(108000 slots for a builder update\)/
      )
    ).toBeTruthy();
  });

  it("limits the added rules to known recipients", () => {
    state.authority = VAULT;
    renderPage();

    fireEvent.click(screen.getByRole("checkbox", { name: "Known recipients only" }));
    fireEvent.change(screen.getByLabelText("Add rules"), {
      target: { value: "interface:chewing.glass/token.transfer@^1" },
    });
    expect(screen.getByText(/allows only your contacts as to/)).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "Review the change" }) as HTMLButtonElement).disabled
    ).toBe(false);

    fireEvent.change(screen.getByLabelText("Add rules"), { target: { value: "org:ore.com" } });
    expect(screen.getByText(/an org: rule has no input/)).toBeTruthy();
  });
});
