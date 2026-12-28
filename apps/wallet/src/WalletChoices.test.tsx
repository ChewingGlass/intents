// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/react";
import type { UiWallet } from "@wallet-standard/ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { WalletChoices } from "@/Connect";
import { installDomStubs } from "@/test/dom";

vi.mock("@/devnet/verifier", () => ({}));

const PHANTOM = { name: "Phantom", icon: "", features: [] } as unknown as UiWallet;

function buttons(wallets: UiWallet[]) {
  render(<WalletChoices wallets={wallets} onChoose={vi.fn()} onOnboard={vi.fn()} />);
  return screen.getAllByRole("button").map((button) => button.textContent);
}

beforeEach(installDomStubs);
afterEach(cleanup);

describe("the ways in", () => {
  it("lead with a new key when the browser has no wallet extension", () => {
    expect(buttons([])).toEqual(["Create a post-quantum key", "Connect wallet"]);
    expect(screen.getByRole("button", { name: "Create a post-quantum key" }).className).toContain(
      "bg-primary"
    );
    expect(screen.getByRole("button", { name: "Connect wallet" }).className).toContain(
      "bg-secondary"
    );
  });

  it("lead with the wallet when the browser has one", () => {
    expect(buttons([PHANTOM])).toEqual(["Connect wallet", "Create a post-quantum key"]);
  });
});
