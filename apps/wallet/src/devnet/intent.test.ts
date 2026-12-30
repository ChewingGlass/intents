import { SetupRefused } from "@intents/client/fee-payer-setup-review";
import { SignatureBufferRefused } from "@intents/client/vector-signature-buffer-review";
import { VectorSubmitRefused } from "@intents/client/vector-submit-review";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { VerifyError } from "@intents/verifier";
import { describe, expect, it, vi } from "vitest";

import { DevnetError } from "@/devnet/errors";
import { OWNER_ED25519 } from "@/devnet/owner";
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

const prepare = vi.fn();
const submit = vi.fn();
const relayed = vi.fn();
vi.mock("@/devnet/vector", async (original) => ({
  ...(await original<typeof import("@/devnet/vector")>()),
  prepareText: async (...input: unknown[]) => prepare(...input) ?? PREVIEW,
  submitText: (...input: unknown[]) => submit(...input),
  relaySigned: (...input: unknown[]) => relayed(...input),
}));

const confirmed = vi.fn();
vi.mock("@/devnet/rpc", () => ({ confirm: (...input: unknown[]) => confirmed(...input) }));

const landed = vi.fn();
vi.mock("@/devnet/payer", async (original) => ({
  ...(await original<typeof import("@/devnet/payer")>()),
  landAsPayer: async (...input: unknown[]) => {
    const signatures: unknown = landed(...input);

    return Array.isArray(signatures) ? signatures : ["landed"];
  },
}));

const review = vi.fn();
const approve = vi.fn();
const reviewBuffer = vi.fn();

const delayCheck = vi.fn(async (): Promise<unknown> => ({ kind: "none" }));
vi.mock("@/devnet/delayed-plan", async (original) => ({
  ...(await original<typeof import("@/devnet/delayed-plan")>()),
  delayCheck: () => delayCheck(),
}));

vi.mock("@/devnet/verifier", () => ({
  reviewVectorText: (...input: unknown[]) => review(...input),
  approveVectorRelay: (...input: unknown[]) => approve(...input),
  reviewSignatureBuffer: (...input: unknown[]) => reviewBuffer(...input),
  signatureBufferOf: async () => "buffer",
  followSetupOf: async () => [],
  resolveIntentAmounts: async (intent: { inputs: Record<string, unknown> }) => intent.inputs,
}));

const setupReview = vi.fn();
vi.mock("@intents/client/fee-payer-setup-review", async (original) => ({
  ...(await original<typeof import("@intents/client/fee-payer-setup-review")>()),
  reviewFeePayerSetup: (...input: unknown[]) => setupReview(...input),
}));

const submitReview = vi.fn();
vi.mock("@intents/client/vector-submit-review", async (original) => ({
  ...(await original<typeof import("@intents/client/vector-submit-review")>()),
  reviewVectorSubmit: (...input: unknown[]) => submitReview(...input),
}));

const wallet: VectorWallet = {
  address: "wallet",
  vault: "vault",
  scope: { kind: "own", address: "scope" },
  index: 0,
  origin: "derived",
};
const session = {
  owner: { address: "owner", kind: OWNER_ED25519 },
  wallet,
  wallets: [wallet],
} as unknown as Session;

/// The session of an ML-DSA-44 owner whose payer is `payer`.
const postQuantumSession = (payer: { address: string }): Session =>
  ({
    ...session,
    owner: { address: "owner", kind: OWNER_ML_DSA_44, publicKey: "key", payer },
  }) as unknown as Session;
const intent = { interface: "a/b@^1", implementation: "a/b.c@^1", inputs: {} };

describe("plan", () => {
  it("refuses a text that the review refuses", async () => {
    review.mockRejectedValue(new VerifyError("signingReview", "the text moves other funds"));
    const { plan } = await import("@/devnet/intent");

    await expect(plan(intent, session, [])).rejects.toThrow(/refused this message/);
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
      guardSteps: [],
    });
    const { plan } = await import("@/devnet/intent");

    await expect(plan(intent, session, [])).rejects.toThrow(/different bunker/);
  });
});

describe("a delayed action", () => {
  const action = { intents: [intent], digest: "digest", delaySeconds: 3600, scope: "followed" };

  it("plans the schedule of its digest in its place", async () => {
    const { plan } = await import("@/devnet/intent");
    review.mockResolvedValue(REVIEWED);
    delayCheck.mockResolvedValueOnce({ kind: "schedule", action });
    prepare.mockClear();

    const planned = await plan(intent, session, []);

    expect(planned.delayed).toEqual(action);
    expect(planned.intents).toEqual([
      {
        interface: "solana.org/guard.schedule@^2",
        implementation: "solana.org/intents.guard.schedule@^2",
        inputs: { wallet: "vault", scope: "followed", action: intent },
      },
    ]);
  });

  it("runs as itself once its wait passed", async () => {
    const { plan } = await import("@/devnet/intent");
    review.mockResolvedValue(REVIEWED);
    const waited = { digest: "digest", delaySeconds: 3600, expiresAt: 9 };
    delayCheck.mockResolvedValueOnce({ kind: "ready", waited });

    const planned = await plan(intent, session, []);

    expect(planned.waited).toEqual(waited);
    expect(planned.intents).toEqual([intent]);
  });
});

describe("the relay fee", () => {
  const reviewedWith = (relayLamports: string | null) => ({
    text: "the text",
    display: "d",
    guarantees: [],
    systemWallet: "vault",
    feePayer: "kora",
    commitment: "c",
    serviceChosen: { issuedAt: 1, expiresAt: 2, relayLamports },
    guardSteps: [],
  });

  it("is accepted up to the page's limit", async () => {
    const { MAX_RELAY_LAMPORTS, plan } = await import("@/devnet/intent");
    review.mockResolvedValue(reviewedWith(String(MAX_RELAY_LAMPORTS)));

    expect((await plan(intent, session, [])).serviceChosen.relayLamports).toBe("100000");
  });

  it("is refused above the page's limit, and when it is no decimal amount", async () => {
    const { plan } = await import("@/devnet/intent");
    review.mockResolvedValue(reviewedWith("100001"));

    await expect(plan(intent, session, [])).rejects.toThrow(/above the wallet's limit/);
    review.mockResolvedValue(reviewedWith("1e9"));

    await expect(plan(intent, session, [])).rejects.toThrow(/above the wallet's limit/);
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
  guardSteps: [],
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
    const migrate = { ...intent, interface: "solana.org/vector.migrate@^2" };

    await expect(plan(migrate, session, [newKey("mint")])).rejects.toThrow(/Migrate/);
  });

  it("plans an ML-DSA-44 owner's new key through the relay with the payer as signature writer", async () => {
    review.mockResolvedValue(REVIEWED);
    const { plan } = await import("@/devnet/intent");
    const owner = postQuantumSession({ address: "payer" });

    const planned = await plan(intent, owner, [newKey("mint")]);

    expect(planned.relay).toBe(true);
    expect(planned.request.signatureWriter).toBe("payer");
    expect(review).toHaveBeenLastCalledWith(expect.objectContaining({ signatureWriter: "payer" }));
  });

  it("lands the signature buffer, the relay and the close in that order", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      signatureBufferMessages: ["fill"],
      closeMessageBytes: "close",
      coSigners: ["mint"],
    });
    approve.mockResolvedValue({ coSigners: ["mint"], commitment: "c", feePayer: "kora" });
    const order: string[] = [];
    landed.mockImplementation((_payer, messages: string[]) => order.push(...messages));
    relayed.mockImplementation(async () => {
      order.push("relay");

      return "landed";
    });
    const key = newKey("mint");
    const payer = { address: "payer" };
    const owner = postQuantumSession(payer);
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, owner, [key]);
    await run(planned, owner, { signature: new Uint8Array(64), envelope: undefined }, [key]);

    expect(order).toEqual(["fill", "relay", "close"]);
    expect(relayed).toHaveBeenLastCalledWith("bQ==", expect.any(Array), "payer");
    expect(approve).toHaveBeenLastCalledWith(
      expect.any(Uint8Array),
      expect.objectContaining({ cluster: expect.any(String), wallet: "wallet", commitment: "c" })
    );
  });

  it("closes the signature buffer and keeps the relay error when the relay fails", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      signatureBufferMessages: ["fill"],
      closeMessageBytes: "close",
      coSigners: [],
    });
    approve.mockResolvedValue({ coSigners: [], commitment: "c", feePayer: "kora" });
    relayed.mockRejectedValue(new Error("relay down"));
    landed.mockClear();
    const owner = postQuantumSession({ address: "payer" });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, owner, []);

    await expect(
      run(planned, owner, { signature: new Uint8Array(64), envelope: undefined }, [])
    ).rejects.toThrow("relay down");
    expect(landed).toHaveBeenLastCalledWith(expect.anything(), ["close"]);
  });

  it("submits the signed text again once when Kora does not know the blockhash", async () => {
    review.mockResolvedValue(REVIEWED);
    const answer = (messageBytes: string) => ({
      signature: null,
      messageBytes,
      signatureBufferMessages: [],
      closeMessageBytes: null,
      coSigners: ["mint"],
    });
    submit.mockReset();
    submit.mockResolvedValueOnce(answer("bQ==")).mockResolvedValueOnce(answer("bg=="));
    approve.mockResolvedValue({ coSigners: ["mint"], commitment: "c", feePayer: "kora" });
    const unknown = {
      kind: "service",
      code: "kora",
      message: "Transaction simulation failed: BlockhashNotFound",
      findings: [],
      logs: [],
      refusal: null,
    } as const;
    relayed.mockReset();
    relayed.mockRejectedValueOnce(new DevnetError(unknown)).mockResolvedValueOnce("landed");
    const key = newKey("mint");
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, session, [key]);
    const signed = { signature: new Uint8Array(64), envelope: undefined };

    const ran = await run(planned, session, signed, [key]);

    expect(ran.signatures).toEqual(["landed"]);
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit).toHaveBeenLastCalledWith("p", signed);
    expect(relayed).toHaveBeenLastCalledWith("bg==", expect.any(Array), undefined);
  });

  it("refuses a service that names a signer beyond the new keys", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      signatureBufferMessages: [],
      closeMessageBytes: null,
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
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      signatureBufferMessages: [],
      closeMessageBytes: null,
      coSigners: ["mint"],
    });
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
    expect(relayed).toHaveBeenCalledWith(
      "bQ==",
      [{ address: "mint", signature: expect.any(String) }],
      undefined
    );
    expect(confirmed).toHaveBeenCalledWith("landed");
  });

  it("refuses an approved message that names another co-signer", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      signatureBufferMessages: [],
      closeMessageBytes: null,
      coSigners: ["mint"],
    });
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

describe("a plan whose relay the service refuses", () => {
  const reason = "the guards cannot count the relay fee; send it without the relay";
  const refuseRelay = () =>
    prepare.mockImplementationOnce(() => {
      throw new DevnetError({
        kind: "service",
        code: "relayUnavailable",
        message: reason,
        findings: [],
        logs: [],
        refusal: null,
      });
    });

  it("goes to an Ed25519 owner's own wallet, which pays", async () => {
    review.mockResolvedValue(REVIEWED);
    refuseRelay();
    const { plan } = await import("@/devnet/intent");
    const planned = await plan(intent, session, []);

    expect(planned.relay).toBe(false);
    expect(prepare).toHaveBeenLastCalledWith(expect.objectContaining({ relay: false }));
  });

  it("keeps the refusal when a new key must sign", async () => {
    refuseRelay();
    const { plan } = await import("@/devnet/intent");

    await expect(plan(intent, session, [newKey("mint")])).rejects.toBeInstanceOf(DevnetError);
  });
});

describe("a request that the relay does not send", () => {
  const migrate = { ...intent, interface: "solana.org/vector.migrate@^2" };
  const signed = { signature: new Uint8Array(64).fill(4), envelope: undefined };
  const direct = {
    ...session,
    owner: { address: "owner", wallet: { name: "Wallet" }, signOwnTransaction: null },
  } as unknown as Session;
  const answer = (fill: string[], close: string | null, setup: string[] = []) => ({
    signature: null,
    messageBytes: "dg==",
    signatureBufferMessages: fill,
    closeMessageBytes: close,
    coSigners: [],
    setupMessages: setup,
  });

  it("reviews the transaction against the prepared message before the owner's wallet signs", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockReset();
    submit.mockResolvedValue(answer([], null));
    submitReview.mockReset();
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(migrate, direct, []);

    await expect(run(planned, direct, signed, [])).rejects.toThrow(/cannot sign transactions/);
    expect(submitReview).toHaveBeenCalledWith({
      prepared: PREVIEW.message,
      submitted: "dg==",
      signature: signed.signature,
      envelope: new Uint8Array(),
      signatureBuffer: null,
      setups: [[]],
    });
  });

  it("refuses a transaction that the review refuses, and the owner's wallet signs nothing", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue(answer([], null));
    submitReview.mockImplementation(() => {
      throw new VectorSubmitRefused("instruction 4 is not the reviewed one");
    });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(migrate, direct, []);

    await expect(run(planned, direct, signed, [])).rejects.toThrow(/refused the transaction/);
  });

  it("lands an ML-DSA-44 owner's buffer, Verify and close once the page reviews them", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue(answer(["fill"], "close"));
    submitReview.mockReset();
    reviewBuffer.mockReset();
    landed.mockReset();
    const order: string[] = [];
    landed.mockImplementation((_payer, messages: string[]) => {
      order.push(...messages);

      return messages.map((message) => `landed ${message}`);
    });
    const owner = postQuantumSession({ address: "payer" });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(migrate, owner, []);

    const ran = await run(planned, owner, signed, []);

    expect(order).toEqual(["fill", "dg==", "close"]);
    expect(ran.signatures).toEqual(["landed fill", "landed close", "landed dg=="]);
    expect(submitReview).toHaveBeenCalledWith(
      expect.objectContaining({ signatureBuffer: "buffer" })
    );
    expect(reviewBuffer).toHaveBeenCalledWith({
      writer: "payer",
      signature: signed.signature,
      fill: ["fill"],
      close: "close",
    });
  });

  it("lands the setup messages before the buffer, the Verify and the close", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue(answer(["fill"], "close", ["update"]));
    submitReview.mockReset();
    reviewBuffer.mockReset();
    setupReview.mockReset();
    landed.mockReset();
    const order: string[] = [];
    landed.mockImplementation((_payer, messages: string[]) => {
      order.push(...messages);

      return messages.map((message) => `landed ${message}`);
    });
    const owner = postQuantumSession({ address: "payer" });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(migrate, owner, []);

    const ran = await run(planned, owner, signed, []);

    expect(setupReview).toHaveBeenCalledWith(["update"], "payer");
    expect(order).toEqual(["update", "fill", "dg==", "close"]);
    expect(ran.signatures.at(-1)).toBe("landed dg==");
  });

  it("lands nothing when the page refuses a setup message", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue(answer(["fill"], "close", ["update"]));
    submitReview.mockReset();
    reviewBuffer.mockReset();
    setupReview.mockImplementation(() => {
      throw new SetupRefused("setup message 1 names the fee payer in an instruction");
    });
    landed.mockReset();
    const owner = postQuantumSession({ address: "payer" });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(migrate, owner, []);

    await expect(run(planned, owner, signed, [])).rejects.toThrow(/refused the transaction/);
    expect(landed).not.toHaveBeenCalled();
    setupReview.mockReset();
  });

  it("lands nothing when the page refuses the signature buffer", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue(answer(["fill"], "close"));
    submitReview.mockReset();
    reviewBuffer.mockRejectedValue(new SignatureBufferRefused("the close is not the expected one"));
    landed.mockReset();
    const owner = postQuantumSession({ address: "payer" });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(migrate, owner, []);

    await expect(run(planned, owner, signed, [])).rejects.toThrow(/refused the transaction/);
    expect(landed).not.toHaveBeenCalled();
  });
});

describe("a relayed request with a signature buffer", () => {
  it("lands nothing and relays nothing when the page refuses the buffer", async () => {
    review.mockResolvedValue(REVIEWED);
    submit.mockResolvedValue({
      signature: null,
      messageBytes: "bQ==",
      signatureBufferMessages: ["fill"],
      closeMessageBytes: "close",
      coSigners: [],
    });
    reviewBuffer.mockRejectedValue(new SignatureBufferRefused("message 1 holds 5 instructions"));
    landed.mockReset();
    relayed.mockReset();
    const owner = postQuantumSession({ address: "payer" });
    const { plan, run } = await import("@/devnet/intent");
    const planned = await plan(intent, owner, []);

    await expect(
      run(planned, owner, { signature: new Uint8Array(64), envelope: undefined }, [])
    ).rejects.toThrow(/refused the transaction/);
    expect(landed).not.toHaveBeenCalled();
    expect(relayed).not.toHaveBeenCalled();
  });
});
