// @vitest-environment jsdom

import { OFFERED } from "@intents/command/test/definitions";
import { BOB } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LabeledAddress } from "@/data";
import { LabelsPage } from "@/Labels";
import { hashOf, routeOf } from "@/Shell";
import { installDomStubs } from "@/test/dom";
import { testRowCommands, testWallet } from "@/test/wallet";

vi.mock("@/devnet/verifier", () => ({}));
vi.mock("@/devnet/command-service", async () => ({
  commandService: (await import("@intents/command/test/service")).testCommandService,
}));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: { address: "Vector", vault: "Vault" },
    wallets: [],
  }),
}));
vi.mock("@/devnet/intent", () => ({ planIntents: vi.fn(), signPlanned: vi.fn(), run: vi.fn() }));
vi.mock("@/devnet/queries", () => ({
  useBooks: () => [],
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));

const WARNING = "Anyone can see your labels";

function shown(book: LabeledAddress[]) {
  const wallet = testWallet({ offered: OFFERED, book });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <LabelsPage wallet={wallet} commands={testRowCommands(vi.fn())} onLanded={() => undefined} />
    </QueryClientProvider>
  );
}

beforeEach(installDomStubs);
afterEach(cleanup);

describe("the labels page", () => {
  it("says once that labels are public, also while the bar holds a labeling command", () => {
    shown([]);
    expect(screen.getAllByText(WARNING)).toHaveLength(1);

    fireEvent.change(screen.getByRole("combobox", { name: "Command" }), {
      target: { value: `label ${BOB} as bob` },
    });
    expect(screen.getAllByText(WARNING)).toHaveLength(1);
  });

  it("says that the book is empty, and lists the labels above the form", () => {
    shown([]);
    expect(screen.getByText("No labels yet.")).toBeTruthy();

    cleanup();
    shown([{ name: "bob", address: BOB, kind: "wallet" }]);
    const list = screen.getByRole("list", { name: "Labels" });
    const add = screen.getByRole("button", { name: "Add a label" });
    expect(list.compareDocumentPosition(add) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("offers no second way to add a label among the bar's actions", () => {
    shown([]);
    expect(
      screen
        .getAllByRole("button", { name: /^(?!About:).*(contact|label)/i })
        .map((b) => b.textContent)
    ).toEqual(["Add a label"]);
  });
});

describe("the labels page's hash", () => {
  it("opens the labels page, also by the hash of the contacts page that it replaced", () => {
    expect(routeOf("#labels")).toEqual({ page: "labels" });
    expect(routeOf("#contacts")).toEqual({ page: "labels" });
    expect(hashOf({ page: "labels" })).toBe("#labels");
  });
});
