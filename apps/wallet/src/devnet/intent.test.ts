import { VerifyError } from "@sdp/intents-verifier";
import { describe, expect, it, vi } from "vitest";

import type { Session } from "@/devnet/session";
import type { VectorWallet } from "@/devnet/vector";

const PREVIEW = {
  preview: "p",
  text: "the text",
  signer: "owner",
  wallet: "wallet",
  systemWallet: "vault",
  message: "bQ==",
  display: [],
  guarantees: [],
  keptOutputs: [],
};

vi.mock("@/devnet/vector", async (original) => ({
  ...(await original<typeof import("@/devnet/vector")>()),
  prepareText: async () => PREVIEW,
}));

const review = vi.fn();
vi.mock("@/devnet/verifier", () => ({
  reviewVectorText: (...input: unknown[]) => review(...input),
}));

const wallet: VectorWallet = {
  address: "wallet",
  vault: "vault",
  scope: { kind: "own", address: "scope" },
  index: 0,
  migrated: false,
};
const session = { owner: { address: "owner" }, wallet, wallets: [wallet] } as unknown as Session;
const intent = { interface: "a/b@^1", implementation: "a/b.c@^1", inputs: {} };

describe("plan", () => {
  it("refuses a text that the review refuses", async () => {
    review.mockRejectedValue(new VerifyError("signingReview", "the text moves other funds"));
    const { plan } = await import("@/devnet/intent");

    await expect(plan(intent, session, [])).rejects.toThrow(/refused the text/);
  });

  it("refuses a text for another vault", async () => {
    review.mockResolvedValue({
      text: "the text",
      display: "d",
      guarantees: [],
      systemWallet: "other",
      feePayer: "x",
      commitment: "c",
      serviceChosen: { issuedAt: 1, expiresAt: 2, relayLamports: null },
    });
    const { plan } = await import("@/devnet/intent");

    await expect(plan(intent, session, [])).rejects.toThrow(/another vault/);
  });
});
