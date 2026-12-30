// @vitest-environment jsdom
import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it, vi } from "vitest";

import { OWN_SCOPE } from "@/test/scope-view";
import { governedWallet, withGuardWallets } from "./guard-wallet";
import type { ScopeView } from "./scope";
import type { Session } from "./session";

const calls = vi.hoisted(() => ({ readScope: vi.fn() }));
vi.mock("@/devnet/scope", async (actual) => ({
  ...(await actual<typeof import("./scope")>()),
  readScope: calls.readScope,
}));

const session = {
  wallet: { vault: "Vault", scope: { kind: "own", address: "Own" } },
} as unknown as Session;

const scopeAt = (address: string, overrides: Partial<ScopeView> = {}): ScopeView => ({
  ...OWN_SCOPE,
  address,
  ...overrides,
});

const cap = (scope: string): IntentRequest =>
  ({
    interface: "solana.org/guard.limitOutflow@^2",
    inputs: { scope, authority: "Vault", wallet: "Vault" },
  }) as unknown as IntentRequest;

describe("the wallet whose counter a guard rule creates", () => {
  it("is the vault for its own scope and for a shared scope", () => {
    expect(governedWallet(scopeAt("Own"), session)).toBe("Vault");
    expect(
      governedWallet(scopeAt("Shared", { kind: "indexed", creator: "Creator" }), session)
    ).toBe("Vault");
  });

  it("is the bunker whose own scope it is, when this vault is only its authority", () => {
    expect(governedWallet(scopeAt("Other", { kind: "own", creator: "OtherVault" }), session)).toBe(
      "OtherVault"
    );
  });

  it("is written into each guard rule, and nothing else changes", async () => {
    calls.readScope.mockImplementation(async (address: string) =>
      address === "Other" ? scopeAt("Other", { creator: "OtherVault" }) : scopeAt(address)
    );
    const send = { interface: "solana.org/token.transfer@^1", inputs: { to: "Bob" } };
    const filled = await withGuardWallets(
      [cap("Own"), cap("Other"), send as unknown as IntentRequest],
      session
    );

    expect(filled.map(({ inputs }) => inputs.wallet)).toEqual(["Vault", "OtherVault", undefined]);
  });
});
