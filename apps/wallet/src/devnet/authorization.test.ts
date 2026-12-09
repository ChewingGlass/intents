import { beforeEach, describe, expect, it, vi } from "vitest";

import { submitCancelUnsentTexts } from "@/devnet/cancel";
import { submitScopeChange } from "@/devnet/scope";
import { relayCoSigned, type ServiceTransaction } from "@/devnet/send";
import type { Session } from "@/devnet/session";

const calls = vi.hoisted(() => ({
  prepareCancel: vi.fn(),
  prepareScope: vi.fn(),
  relayTransaction: vi.fn(),
  submitCancel: vi.fn(),
  submitScope: vi.fn(),
  reviewOwnerAuthorization: vi.fn(),
  approveBunkerRelay: vi.fn(),
  signOwnerText: vi.fn(),
  readBunkerState: vi.fn(),
}));

vi.mock("@/devnet/config", () => ({
  CLUSTER: "devnet",
  RELAY_EXECUTION: { type: "relay", relay: "local-kora" },
  service: calls,
}));
vi.mock("@/devnet/verifier", () => ({
  approveBunkerRelay: calls.approveBunkerRelay,
  reviewOwnerAuthorization: calls.reviewOwnerAuthorization,
}));
vi.mock("@/devnet/owner", () => ({ signOwnerText: calls.signOwnerText }));
vi.mock("@/devnet/bunker-state", () => ({ readBunkerState: calls.readBunkerState }));

const SESSION: Session = {
  owner: {
    wallet: { name: "Test wallet" },
    kind: 0,
    identity: new Uint8Array(32),
    address: "owner",
    sign: vi.fn(),
    signOwnTransaction: null,
  },
  bunker: {
    bunker: "bunker",
    owner: "owner",
    ownerKind: 0,
    createKey: "create-key",
    vaultIndex: 0,
    vault: "vault",
    book: "book",
    opened: true,
    walletRegistered: true,
    maxMessageAgeSeconds: 300,
    lanes: [],
    epochNonce: "epoch",
    scope: null,
    relay: { feePayer: "payer", recipient: "recipient", mint: "mint", amount: "1" },
  },
};

beforeEach(() => {
  vi.resetAllMocks();
  calls.readBunkerState.mockResolvedValue({
    bunker: "bunker",
    vault: "vault",
    epoch: new Uint8Array(32),
    scope: { mode: "open", entries: [] },
  });
});

describe("owner authorization", () => {
  it("reviews the cancel against the connected owner and configured network before signing", async () => {
    calls.prepareCancel.mockResolvedValue({
      text: "unrelated text",
      authorization: { lane: null, nonce: "epoch" },
    });
    calls.reviewOwnerAuthorization.mockRejectedValue(new Error("text differs"));

    await expect(submitCancelUnsentTexts(SESSION)).rejects.toThrow("text differs");
    expect(calls.reviewOwnerAuthorization).toHaveBeenCalledWith(
      {
        kind: "cancel",
        owner: "owner",
        bunker: "bunker",
        vaultIndex: 0,
        vault: "vault",
        cluster: "devnet",
      },
      "unrelated text"
    );
    expect(calls.signOwnerText).not.toHaveBeenCalled();
    expect(calls.submitCancel).not.toHaveBeenCalled();
  });

  it("reviews the requested scope edit even when the response describes another edit", async () => {
    const change = { add: ["org:example.com"], remove: [], mode: "scoped" } as const;
    calls.prepareScope.mockResolvedValue({
      text: "unrelated text",
      authorization: { add: [], mode: "open", issuedAt: 100, expiresAt: 200, nonce: "epoch" },
    });
    calls.reviewOwnerAuthorization.mockRejectedValue(new Error("text differs"));

    await expect(
      submitScopeChange(SESSION, { ...change, add: [...change.add], remove: [] })
    ).rejects.toThrow("text differs");
    expect(calls.reviewOwnerAuthorization).toHaveBeenCalledWith(
      {
        ...change,
        kind: "scope",
        owner: "owner",
        bunker: "bunker",
        vaultIndex: 0,
        vault: "vault",
        cluster: "devnet",
        issuedAt: 100,
        expiresAt: 200,
      },
      "unrelated text"
    );
    expect(calls.signOwnerText).not.toHaveBeenCalled();
    expect(calls.submitScope).not.toHaveBeenCalled();
  });

  it("keeps the generated key idle when the message has no relay proof", async () => {
    const sign = vi.fn();
    const transaction: ServiceTransaction = {
      messageBytes: "AQ==",
      version: 1,
      presigned: [],
      lastValidBlockHeight: "1",
    };
    const approval = {
      owner: "owner",
      vault: "vault",
      signature: "signature",
      commitment: "commitment",
    };
    calls.approveBunkerRelay.mockResolvedValue(null);

    await expect(
      relayCoSigned(transaction, null, approval, [{ address: "new", sign }])
    ).rejects.toThrow("The relay requires different keys");
    expect(sign).not.toHaveBeenCalled();
    expect(calls.relayTransaction).not.toHaveBeenCalled();
  });
});
