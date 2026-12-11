import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { submitProposal } from "@/devnet/rotation";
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

  it("plans a rotation as bunker/owner.propose, with the kind and an expiry six days out", async () => {
    const now = 1_700_000_000_000;
    const owner = { address: "next-owner", kind: OWNER_ML_DSA_44 } as const;

    const { proposal } = await submitProposal(SESSION, owner, now);

    expect(calls.plan.mock.calls[0]?.[0]).toEqual({
      interface: "bunker/owner.propose@^1",
      implementation: "bunker/bunker.owner.propose@^1",
      inputs: { vault: "vault", owner: "next-owner", ownerKind: "1", expiresAt: "1700518400" },
    });
    expect(calls.plan.mock.calls[0]?.[2]).toEqual([]);
    expect(proposal).toEqual({
      vault: "vault",
      bunker: "bunker",
      owner,
      expiresAt: 1_700_518_400n,
    });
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
