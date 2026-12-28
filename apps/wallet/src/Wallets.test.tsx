// @vitest-environment jsdom

import { MIGRATED_WALLET_WARNING, recordWallet } from "@intents/client/vector-confirmed-wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { OWNER_ED25519, type Owner } from "@/devnet/owner";
import { accountToStart, actingAs, type Session } from "@/devnet/session";
import type { VectorWallet } from "@/devnet/vector";
import { nextOwnIndex } from "@/devnet/vector";
import { rememberActiveWallet } from "@/devnet/wallet-records";
import { installDomStubs } from "@/test/dom";
import { testRowCommands, testWallet } from "@/test/wallet";
import { WalletsPage } from "@/Wallets";

const owner = { address: "Owner", kind: OWNER_ED25519 } as unknown as Owner;
const derived: VectorWallet = {
  address: "Derived",
  vault: "Vau1t11111111111111111111111111111111111111",
  scope: { kind: "own", address: "Scope" },
  index: 0,
  origin: "derived",
};
const migrated: VectorWallet = {
  ...derived,
  address: "Migrated",
  index: 65_535,
  origin: "migrated",
};
const session: Session = { owner, wallet: derived, wallets: [derived, migrated] };

vi.mock("@/devnet/session-context", () => ({ useSession: () => session }));
vi.mock("@/devnet/scope", async (original) => ({
  ...(await original<typeof import("@/devnet/scope")>()),
  useScope: () => null,
}));
const book = vi.hoisted(() => ({ data: [] as { name: string; address: string; kind: string }[] }));

vi.mock("@/devnet/queries", () => ({ useBook: () => book }));
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

const startLabel = vi.fn();
const commands = testRowCommands(startLabel);

function openWallets() {
  const onSwitch = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <WalletsPage
        wallet={testWallet()}
        commands={commands}
        onSwitch={onSwitch}
        onOpened={vi.fn()}
      />
    </QueryClientProvider>
  );

  return onSwitch;
}

beforeEach(() => {
  installDomStubs();
  localStorage.clear();
  book.data = [];
  startLabel.mockClear();
});
afterEach(cleanup);

describe("the account to start with", () => {
  it("is not a migrated wallet that this browser did not record", () => {
    rememberActiveWallet(owner.address, migrated.address);

    expect(accountToStart(owner, [migrated])).toBeNull();
    expect(accountToStart(owner, [migrated, derived])).toBe(derived);
  });

  it("is a migrated wallet that the owner moved here", () => {
    recordWallet(owner.address, migrated.address);

    expect(accountToStart(owner, [migrated])).toBe(migrated);
  });

  it("is a migrated wallet that the owner selected here", () => {
    actingAs(session, migrated);

    expect(accountToStart(owner, [derived, migrated])).toBe(migrated);
  });
});

describe("the index of the next wallet", () => {
  it("does not follow the index of a migrated wallet", () => {
    expect(nextOwnIndex([derived, migrated])).toBe(1);
  });
});

describe("the name of a bunker", () => {
  it("shows a stored label as a name, with no note and no action", () => {
    book.data = [{ name: "savings", address: derived.vault, kind: "vault" }];
    openWallets();

    expect(screen.getAllByText("savings").length).toBeGreaterThan(0);
    expect(screen.queryByText("No name yet")).toBeNull();
    expect(screen.queryByRole("button", { name: "Name this bunker" })).toBeNull();
  });

  it("shows the fallback with a note, and an action for the bunker in use only", () => {
    openWallets();

    expect(screen.getAllByText("No name yet")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "Name this bunker" }));
    expect(startLabel.mock.calls[0]?.[0].text).toBe(`label ${derived.vault} as "Bunker 0"`);
  });
});

describe("selecting a migrated wallet", () => {
  it("warns before the first use, then switches", () => {
    const onSwitch = openWallets();

    fireEvent.click(screen.getByRole("button", { name: "Use" }));
    expect(screen.getByText(MIGRATED_WALLET_WARNING)).toBeTruthy();
    expect(onSwitch).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Use anyway" }));
    expect(onSwitch).toHaveBeenCalledWith(migrated);
  });

  it("switches at once when this browser recorded it", () => {
    recordWallet(owner.address, migrated.address);
    const onSwitch = openWallets();

    fireEvent.click(screen.getByRole("button", { name: "Use" }));
    expect(onSwitch).toHaveBeenCalledWith(migrated);
  });
});
