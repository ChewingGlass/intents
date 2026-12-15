import { VerifyError } from "@intents/verifier";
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

const submit = vi.fn();
const relayed = vi.fn();
vi.mock("@/devnet/vector", async (original) => ({
  ...(await original<typeof import("@/devnet/vector")>()),
  prepareText: async () => PREVIEW,
  submitText: (...input: unknown[]) => submit(...input),
  relaySigned: (...input: unknown[]) => relayed(...input),
}));

const confirmed = vi.fn();
vi.mock("@/devnet/rpc", () => ({ confirm: (...input: unknown[]) => confirmed(...input) }));

const review = vi.fn();
const approve = vi.fn();
vi.mock("@/devnet/verifier", () => ({
  reviewVectorText: (...input: unknown[]) => review(...input),
  approveVectorRelay: (...input: unknown[]) => approve(...input),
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

const REVIEWED = {
  text: "the text",
  display: "d",
  guarantees: [],
  systemWallet: "vault",
  feePayer: "kora",
  commitment: "c",
  serviceChosen: { issuedAt: 1, expiresAt: 2, relayLamports: null },
};

const newKey = (address: string) => ({
  address,
  sign: vi.fn(async () => new Uint8Array(64).fill(1)),
});

describe("a request with a new key", () => {
  it("rides the relay for an Ed25519 owner", async () => {
    review.mockResolvedValue(REVIEWED);
    const { plan } = await import("@/devnet/intent");

    expect((await plan(intent, session, [newKey("mint")])).relay).toBe(true);
  });

  it("refuses a Migrate that creates an account", async () => {
    const { plan } = await import("@/devnet/intent");
    const migrate = { ...intent, interface: "chewing.glass/vector.migrate@^2" };

    await expect(plan(migrate, session, [newKey("mint")])).rejects.toThrow(/Migrate/);
  });

  it("refuses an ML-DSA-44 owner", async () => {
    const { plan } = await import("@/devnet/intent");
    const postQuantum = { payer: { address: "payer" } };
    const owner = { ...session, postQuantum } as unknown as Session;

    await expect(plan(intent, owner, [newKey("mint")])).rejects.toThrow(/ML-DSA-44/);
  });

  it("refuses a service that names a signer beyond the new keys", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      coSigners: ["mint", "other"],
    });
    const key = newKey("mint");
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, session, [key]);
    const signed = { signature: new Uint8Array(64), envelope: undefined };

    await expect(run(planned, session, signed, [key])).rejects.toBeDefined();
    expect(key.sign).not.toHaveBeenCalled();
    expect(relayed).not.toHaveBeenCalled();
  });

  it("signs the approved message and relays the signatures", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({ signature: null, messageBytes: "bQ==", coSigners: ["mint"] });
    approve.mockResolvedValue({ coSigners: ["mint"], commitment: "c", feePayer: "kora" });
    relayed.mockResolvedValue("landed");
    const key = newKey("mint");
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, session, [key]);
    const ran = await run(
      planned,
      session,
      { signature: new Uint8Array(64), envelope: undefined },
      [key]
    );

    expect(ran.signatures).toEqual(["landed"]);
    expect(relayed).toHaveBeenCalledWith("bQ==", [
      { address: "mint", signature: expect.any(String) },
    ]);
    expect(confirmed).toHaveBeenCalledWith("landed");
  });

  it("refuses an approved message that names another co-signer", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({ signature: null, messageBytes: "bQ==", coSigners: ["mint"] });
    approve.mockResolvedValue({ coSigners: ["mint", "other"], commitment: "c", feePayer: "kora" });
    relayed.mockClear();
    const key = newKey("mint");
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, session, [key]);

    await expect(
      run(planned, session, { signature: new Uint8Array(64), envelope: undefined }, [key])
    ).rejects.toBeDefined();
    expect(key.sign).not.toHaveBeenCalled();
    expect(relayed).not.toHaveBeenCalled();
  });
});
