// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { ScopeView } from "@/devnet/scope";
import { ScopePage } from "@/Scope";
import { installDomStubs } from "@/test/dom";

const VAULT = "Vau1t11111111111111111111111111111111111111";
const OTHER = "0ther1111111111111111111111111111111111111";

const state = vi.hoisted(() => ({ kind: "own" as "own" | "shared", authority: "" }));

vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: {
      address: "Vector",
      vault: "Vau1t11111111111111111111111111111111111111",
      index: 0,
      scope: { kind: state.kind, address: "Scope" },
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
    follows: null,
    guards: [],
    rules: [{ rule: "org:solana.org", limits: [] }],
  }),
}));
vi.mock("@/devnet/scope-limits", () => ({ limitTexts: async () => [] }));
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

afterEach(cleanup);

function renderPage() {
  installDomStubs();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ScopePage onLanded={() => undefined} onOpened={() => undefined} />
    </QueryClientProvider>
  );
}

describe("the scope page", () => {
  it("offers the edit of an own scope and the move to a shared one", () => {
    state.kind = "own";
    state.authority = VAULT;
    renderPage();

    fireEvent.change(screen.getByLabelText("Add rules"), { target: { value: "org:ore.com" } });

    expect(
      (screen.getByRole("button", { name: "Review the change" }) as HTMLButtonElement).disabled
    ).toBe(false);
    expect(screen.queryByRole("button", { name: "Use the own scope" })).toBeNull();
    expect(screen.getByRole("button", { name: "Join a shared scope" })).toBeTruthy();
  });

  it("names the authority of a shared scope that another account governs and disables the edit", () => {
    state.kind = "shared";
    state.authority = OTHER;
    renderPage();

    expect(screen.getByText(/cannot edit the scope/)).toBeTruthy();
    expect(screen.getByLabelText("Add rules").matches(":disabled")).toBe(true);
    expect(
      (screen.getByRole("button", { name: "Review the change" }) as HTMLButtonElement).disabled
    ).toBe(true);
    expect(screen.getByRole("button", { name: "Use the own scope" })).toBeTruthy();
  });
});
