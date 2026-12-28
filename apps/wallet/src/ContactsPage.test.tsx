// @vitest-environment jsdom

import { OFFERED } from "@intents/command/test/definitions";
import { BOB } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ContactsPage } from "@/Contacts";
import type { Contact } from "@/data";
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

const WARNING = "Anyone can see your contacts";

function shown(book: Contact[]) {
  const wallet = testWallet({ offered: OFFERED, book });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ContactsPage
        wallet={wallet}
        commands={testRowCommands(vi.fn())}
        onLanded={() => undefined}
      />
    </QueryClientProvider>
  );
}

beforeEach(installDomStubs);
afterEach(cleanup);

describe("the contacts page", () => {
  it("says once that names are public, also while the bar holds a naming command", () => {
    shown([]);
    expect(screen.getAllByText(WARNING)).toHaveLength(1);

    fireEvent.change(screen.getByRole("combobox", { name: "Command" }), {
      target: { value: `label ${BOB} as bob` },
    });
    expect(screen.getAllByText(WARNING)).toHaveLength(1);
  });

  it("says that the book is empty, and lists the contacts above the form", () => {
    shown([]);
    expect(screen.getByText("No contacts yet. Add one below.")).toBeTruthy();

    cleanup();
    shown([{ name: "bob", address: BOB, kind: "wallet" }]);
    const list = screen.getByRole("list", { name: "Contacts" });
    const add = screen.getByRole("button", { name: "Add contact" });
    expect(list.compareDocumentPosition(add) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("offers no second way to add a contact among the bar's actions", () => {
    shown([]);
    expect(
      screen.getAllByRole("button", { name: /contact|label/i }).map((b) => b.textContent)
    ).toEqual(["Add contact"]);
  });
});
