// @vitest-environment jsdom

import { MIGRATED_WALLET_WARNING } from "@intents/client/vector-confirmed-wallet";
import { Sidebar } from "@solana/ui/sidebar";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { BunkerSwitcher } from "@/BunkerSwitcher";
import { OWNER_ED25519, type Owner } from "@/devnet/owner";
import type { Session } from "@/devnet/session";
import type { VectorWallet } from "@/devnet/vector";
import { installDomStubs } from "@/test/dom";

const owner = { address: "Owner", kind: OWNER_ED25519 } as unknown as Owner;
const main: VectorWallet = {
  address: "Main",
  vault: "MainVault",
  scope: { kind: "own", address: "Scope" },
  index: 0,
  origin: "derived",
};
const old: VectorWallet = {
  ...main,
  address: "Old",
  vault: "OldVault",
  index: 7,
  origin: "migrated",
};
const session: Session = { owner, wallet: main, wallets: [main, old] };

const BOOKS: Record<string, { name: string; address: string; kind: string }[]> = {
  MainVault: [{ name: "Savings", address: "MainVault", kind: "wallet" }],
  OldVault: [],
};

vi.mock("@/devnet/session-context", () => ({ useSession: () => session }));
vi.mock("@/devnet/queries", () => ({
  useBook: (vault: string) => ({ data: BOOKS[vault] }),
  useLamports: (vault: string) => ({ data: vault === "MainVault" ? 1_500_000_000 : 0 }),
}));

function opened() {
  const onSwitch = vi.fn();
  render(
    <Sidebar.Root aria-label="Main">
      <BunkerSwitcher onSwitch={onSwitch} />
    </Sidebar.Root>
  );
  fireEvent.click(screen.getByRole("button", { name: /Bunker in use: Savings/ }));

  return { onSwitch, list: screen.getByRole("list", { name: "Your bunkers" }) };
}

beforeEach(() => {
  installDomStubs();
  localStorage.clear();
});
afterEach(cleanup);

it("lists the key's bunkers with their balances, and marks the one in use", () => {
  const { list } = opened();
  const [inUse, other] = within(list).getAllByRole("button");

  expect(inUse?.textContent).toContain("Savings");
  expect(inUse?.textContent).toContain("1.5 SOL");
  expect(inUse?.getAttribute("aria-current")).toBe("true");
  expect(within(inUse ?? list).getByLabelText("In use")).toBeTruthy();
  expect(other?.textContent).toContain("Bunker 7");
  expect(other?.textContent).toContain("No name yet");
  expect(screen.getByRole("link", { name: "Open a new bunker" }).getAttribute("href")).toBe(
    "#wallets"
  );
  expect(screen.getByRole("link", { name: "Manage bunkers" })).toBeTruthy();
});

it("warns before it switches to a migrated bunker, then switches", () => {
  const { onSwitch, list } = opened();
  const other = within(list).getAllByRole("button")[1];
  if (other === undefined) throw new Error("The list has no second bunker.");

  fireEvent.click(other);
  expect(screen.getByText(MIGRATED_WALLET_WARNING)).toBeTruthy();
  expect(onSwitch).not.toHaveBeenCalled();

  fireEvent.click(within(list).getByRole("button", { name: /Use anyway/ }));
  expect(onSwitch).toHaveBeenCalledWith(old);
});

it("switches at once to a bunker that may start by itself", () => {
  session.wallets = [main, { ...old, origin: "derived" }];
  const { onSwitch, list } = opened();
  const other = within(list).getAllByRole("button")[1];
  if (other === undefined) throw new Error("The list has no second bunker.");

  fireEvent.click(other);
  expect(onSwitch).toHaveBeenCalledWith(session.wallets[1]);
  session.wallets = [main, old];
});
