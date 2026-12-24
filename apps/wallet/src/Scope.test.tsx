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
  minimumVersionAgeSlots: 0n,
  follows: null,
  guards: [{ program: "Guard", config: "Config" }],
  rules: [{ rule: "org:followed.com", limits: [] }],
};

const state = vi.hoisted(() => ({ authority: "", follows: null as string | null }));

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
    loosenDelayHours: 0,
    minimumVersionAgeSlots: 0n,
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
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

afterEach(() => {
  cleanup();
  state.follows = null;
});

function renderPage() {
  installDomStubs();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ScopePage onLanded={() => undefined} onOpened={() => undefined} />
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
});
