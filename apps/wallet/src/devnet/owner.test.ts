import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { VerifyError } from "@intents/verifier";
import { describe, expect, it, vi } from "vitest";

import { utf8 } from "@/devnet/bytes";
import { OWNER_ED25519, type OwnerKind, type OwnerSigner, signOwnerText } from "@/devnet/owner";

const envelope = vi.fn();
vi.mock("@/devnet/verifier", () => ({
  vectorEnvelopeOf: (...input: unknown[]) => envelope(...input),
}));

const TEXT = "send 1 SOL";
const SIGNATURE = new Uint8Array(64).fill(9);
const ENVELOPED = Uint8Array.from([0xff, ...utf8("solana offchain"), 1, 1, ...utf8(TEXT)]);

function owner(kind: OwnerKind, signedMessage: Uint8Array): OwnerSigner {
  return {
    wallet: { name: "Wallet" },
    kind,
    identity: new Uint8Array(32),
    address: "owner",
    sign: async () => ({ signature: SIGNATURE, signedMessage }),
    signOwnTransaction: null,
  };
}

describe("signOwnerText", () => {
  it("sends no envelope for the raw text", async () => {
    envelope.mockReset();

    expect(await signOwnerText(owner(OWNER_ED25519, utf8(TEXT)), TEXT)).toEqual({
      signature: SIGNATURE,
      envelope: undefined,
    });
    expect(envelope).not.toHaveBeenCalled();
  });

  it("sends the envelope of an Ed25519 wallet's off-chain message, as the verifier reads it", async () => {
    envelope.mockReset().mockResolvedValue("AQE=");
    const signed = await signOwnerText(owner(OWNER_ED25519, ENVELOPED), TEXT);

    expect(signed).toEqual({ signature: SIGNATURE, envelope: "AQE=" });
    expect(envelope).toHaveBeenCalledWith("owner", TEXT, {
      signature: SIGNATURE,
      signedMessage: ENVELOPED,
    });
  });

  it("names what the wallet signed when the verifier refuses it", async () => {
    envelope
      .mockReset()
      .mockRejectedValue(new VerifyError("signedMessage", "an off-chain message of another text"));

    await expect(signOwnerText(owner(OWNER_ED25519, ENVELOPED), TEXT)).rejects.toThrow(
      "Wallet signed an off-chain message of another text, so Bunker stopped."
    );
  });

  it("refuses an envelope from an ML-DSA-44 owner, whose verifier takes only the raw text", async () => {
    envelope.mockReset();

    await expect(signOwnerText(owner(OWNER_ML_DSA_44, ENVELOPED), TEXT)).rejects.toThrow(
      "Wallet signed something other than the message, so Bunker stopped."
    );
    expect(envelope).not.toHaveBeenCalled();
  });
});
