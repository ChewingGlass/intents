import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { OwnerSigner } from "@/devnet/owner";
import { submitSetOwner } from "@/devnet/rotation";
import { submitScopeChange } from "@/devnet/scope";
import type { Session } from "@/devnet/session";

const calls = vi.hoisted(() => ({ plan: vi.fn(), run: vi.fn(), signOwnerText: vi.fn() }));

vi.mock("@/devnet/intent", () => ({ plan: calls.plan, run: calls.run }));
vi.mock("@/devnet/owner", () => ({ signOwnerText: calls.signOwnerText }));
vi.mock("@/devnet/bunker", () => ({ servedBunker: vi.fn() }));
vi.mock("@/devnet/wallets", () => ({ connectWallet: vi.fn(), walletClient: {} }));
vi.mock("@/devnet/config", () => ({ service: {} }));

const SESSION = {
  owner: { address: "owner" },
  bunker: {
    bunker: "bunker",
    vaultIndex: 0,
    vault: "vault",
    relay: { feePayer: "payer", recipient: "recipient", mint: "mint", amount: "1" },
  },
} as unknown as Session;

beforeEach(() => {
  vi.resetAllMocks();
  calls.plan.mockResolvedValue({ authorization: "reviewed" });
  calls.signOwnerText.mockResolvedValue({ signature: "signature", signedForm: { kind: "text" } });
  calls.run.mockResolvedValue({ signatures: ["landed"] });
});

describe("admin intents", () => {
  it("plans a widening as bunker/scope.widen for the vault, with the mode after the change", async () => {
    const signature = await submitScopeChange(SESSION, {
      kind: "widen",
      add: ["interface:chewing.glass/token.transfer@^1"],
      mode: "scoped",
    });

    expect(signature).toBe("landed");
    expect(calls.plan.mock.calls[0]?.[0]).toEqual({
      interface: "bunker/scope.widen@^1",
      implementation: "bunker/bunker.scope.widen@^1",
      inputs: {
        vault: "vault",
        add: ["interface:chewing.glass/token.transfer@^1"],
        mode: "scoped",
      },
    });
  });

  it("plans a narrowing as bunker/scope.narrow", async () => {
    await submitScopeChange(SESSION, {
      kind: "narrow",
      remove: ["org:example.com"],
      mode: "scoped",
    });

    expect(calls.plan.mock.calls[0]?.[0]).toEqual({
      interface: "bunker/scope.narrow@^1",
      implementation: "bunker/bunker.scope.narrow@^1",
      inputs: { vault: "vault", remove: ["org:example.com"], mode: "scoped" },
    });
  });

  it("plans a rotation to a Solana wallet as bunker/owner.set, which the new key signs", async () => {
    const signer = { kind: OWNER_ED25519, address: "wallet-owner" } as unknown as OwnerSigner;
    const key = { address: "wallet-owner", sign: vi.fn() };

    await submitSetOwner(SESSION, { signer, key });

    expect(calls.plan.mock.calls[0]?.[0]).toEqual({
      interface: "bunker/owner.set@^1",
      implementation: "bunker/bunker.owner.set.ed25519@^1",
      inputs: { vault: "vault", owner: "wallet-owner" },
    });
    expect(calls.plan.mock.calls[0]?.[2]).toEqual([key]);
    expect(calls.run.mock.calls[0]?.[2]).toEqual([key]);
  });

  it("signs nothing when the plan fails its review", async () => {
    calls.plan.mockRejectedValue(new Error("text differs"));

    await expect(
      submitScopeChange(SESSION, { kind: "narrow", remove: [], mode: "scoped" })
    ).rejects.toThrow("text differs");
    expect(calls.signOwnerText).not.toHaveBeenCalled();
    expect(calls.run).not.toHaveBeenCalled();
  });

  it("signs the reviewed text with the bunker that it runs on", async () => {
    await submitScopeChange(SESSION, { kind: "narrow", remove: [], mode: "scoped" });

    expect(calls.signOwnerText).toHaveBeenCalledWith(SESSION.owner, "reviewed", "bunker");
  });
});
