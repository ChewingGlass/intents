import { base58, fromBase64, toBase64 } from "@intents/client/encoding";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { afterEach, describe, expect, it, vi } from "vitest";

import { isPreviewExpired } from "@/devnet/errors";
import { OWNER_ED25519, type Owner } from "@/devnet/owner";
import { feePayerOf, landAsPayer, payerOf, payerTransaction, routeOf } from "@/devnet/payer";

const SIGNATURE = new Uint8Array(64).fill(7);

const payer = { address: "payer", sign: async () => SIGNATURE };
const ed25519Owner = { address: "owner", kind: OWNER_ED25519 } as unknown as Owner;
const postQuantumOwner = {
  address: "identity",
  kind: OWNER_ML_DSA_44,
  publicKey: "key",
  payer,
} as unknown as Owner;

describe("the owner of each scheme", () => {
  it("is named in the routes by its scheme", () => {
    expect(routeOf(ed25519Owner)).toEqual({ scheme: "ed25519", owner: "owner" });
    expect(routeOf(postQuantumOwner)).toEqual({
      scheme: "mlDsa44",
      owner: "key",
      identity: "identity",
    });
  });

  it("pays with the payer of an ML-DSA-44 owner and with itself otherwise", () => {
    expect(payerOf(ed25519Owner)).toBeUndefined();
    expect(feePayerOf(ed25519Owner)).toBe("owner");
    expect(payerOf(postQuantumOwner)).toBe(payer);
    expect(feePayerOf(postQuantumOwner)).toBe("payer");
  });
});

describe("payerTransaction", () => {
  it("puts the signature after a v1 message", () => {
    const message = Uint8Array.from([0x81, 1, 2, 3]);
    const wire = payerTransaction(message, SIGNATURE);

    expect(wire.length).toBe(message.length + 64);
    expect([...wire.subarray(0, 4)]).toEqual([0x81, 1, 2, 3]);
    expect([...wire.subarray(4)]).toEqual([...SIGNATURE]);
  });

  it("puts the count and the signature before a legacy message", () => {
    const message = Uint8Array.from([1, 0, 0, 9]);
    const wire = payerTransaction(message, SIGNATURE);

    expect(wire[0]).toBe(1);
    expect([...wire.subarray(1, 65)]).toEqual([...SIGNATURE]);
    expect([...wire.subarray(65)]).toEqual([...message]);
  });
});

const FRESH_BLOCKHASH = new Uint8Array(32).fill(5);

/// A v1 message that only `payer` signs, at a blockhash of 9s.
function payerMessage(payer: Uint8Array): Uint8Array {
  const message = new Uint8Array(42 + 32);
  message.set([0x81, 1, 0, 0]);
  message.set(new Uint8Array(32).fill(9), 8);
  message.set(payer, 42);

  return message;
}

/// Devnet as the page sees it: the first send names an unknown blockhash, and later sends land.
function devnet(sent: Uint8Array[]) {
  return async (_url: string, init: { body: string }) => {
    const { method, params } = JSON.parse(init.body) as { method: string; params: unknown[] };
    const answer = (result: unknown) =>
      new Response(JSON.stringify({ jsonrpc: "2.0", id: 1, result }));

    switch (method) {
      case "sendTransaction": {
        sent.push(fromBase64(String(params[0])));
        if (sent.length > 1) return answer("landed");

        const error = {
          code: -32002,
          message: "Transaction simulation failed: Blockhash not found",
        };
        return new Response(JSON.stringify({ jsonrpc: "2.0", id: 1, error }));
      }
      case "getLatestBlockhash":
        return answer({
          context: { slot: 1 },
          value: { blockhash: base58(FRESH_BLOCKHASH), lastValidBlockHeight: 9 },
        });
      case "getSignatureStatuses":
        return answer({
          context: { slot: 1 },
          value: [{ confirmationStatus: "confirmed", err: null }],
        });
      default:
        throw new Error(`unexpected ${method}`);
    }
  };
}

describe("landAsPayer", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("signs a message again at a new blockhash once, when the node does not know the first", async () => {
    const address = new Uint8Array(32).fill(4);
    const signed: Uint8Array[] = [];
    const payer = {
      address: base58(address),
      sign: async (message: Uint8Array) => {
        signed.push(message);
        return new Uint8Array(64).fill(signed.length);
      },
    };
    const sent: Uint8Array[] = [];
    vi.stubGlobal("fetch", devnet(sent));

    const message = payerMessage(address);
    await expect(landAsPayer(payer, [toBase64(message)])).resolves.toEqual(["landed"]);

    const resigned = signed[1] ?? new Uint8Array();
    expect(sent).toHaveLength(2);
    expect([...resigned.subarray(8, 40)]).toEqual([...FRESH_BLOCKHASH]);
    expect([...resigned.subarray(40)]).toEqual([...message.subarray(40)]);
  });

  it("asks for a refresh, not a new signature, for a message that another key signs", async () => {
    const payer = {
      address: base58(new Uint8Array(32).fill(4)),
      sign: async () => new Uint8Array(64),
    };
    vi.stubGlobal("fetch", devnet([]));

    const other = payerMessage(new Uint8Array(32).fill(6));
    const error = await landAsPayer(payer, [toBase64(other)]).catch((caught: unknown) => caught);

    expect(error).toMatchObject({ failure: { kind: "blockhashNotFound" } });
    expect(isPreviewExpired(error)).toBe(true);
  });
});
