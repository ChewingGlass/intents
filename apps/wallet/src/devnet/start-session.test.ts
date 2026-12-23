// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { OwnerSigner } from "@/devnet/owner";
import { OWNER_ED25519 } from "@/devnet/owner";
import type { NewWalletScope } from "@/devnet/scope-choice";
import type { SetupHooks } from "@/devnet/session";

const calls = vi.hoisted(() => ({ fundVault: vi.fn(), openOrFindWallet: vi.fn() }));

vi.mock("@/devnet/session", () => ({ fundVault: calls.fundVault }));
vi.mock("@/devnet/new-wallet", () => ({
  DEFAULT_WALLET_SCOPE: { kind: "default" },
  openOrFindWallet: calls.openOrFindWallet,
}));

const owner = { address: "owner", kind: OWNER_ED25519 } as unknown as OwnerSigner;
const session = { wallet: { vault: "vault" } };

function hooks(askScope: SetupHooks["askScope"]): SetupHooks {
  return {
    onStep: vi.fn(),
    onNeedsFunds: vi.fn(),
    askScope,
    signal: new AbortController().signal,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  calls.openOrFindWallet.mockResolvedValue(session);
});

describe("the setup of an Ed25519 owner", () => {
  it("asks for the scope of a new account and funds the vault after the open", async () => {
    const { startSession } = await import("@/devnet/start-session");
    const chosen: NewWalletScope = { kind: "custom", entries: ["org:solana.org"] };
    const askScope = vi.fn().mockResolvedValue(chosen);
    calls.openOrFindWallet.mockImplementation(async (_owner, _access, choose) => {
      expect(await choose(null)).toBe(chosen);

      return session;
    });

    await expect(startSession(owner, hooks(askScope))).resolves.toBe(session);

    expect(askScope).toHaveBeenCalledOnce();
    expect(calls.fundVault).toHaveBeenCalledWith(owner, session.wallet, expect.anything());
  });

  it("does not ask when the owner has an account", async () => {
    const { startSession } = await import("@/devnet/start-session");
    const askScope = vi.fn();
    calls.openOrFindWallet.mockImplementation(async (_owner, _access, choose) => {
      expect(await choose({ address: "wallet" })).toEqual({ kind: "default" });

      return session;
    });

    await startSession(owner, hooks(askScope));

    expect(askScope).not.toHaveBeenCalled();
  });
});
