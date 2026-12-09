import { base58 } from "@sdp/intents-client/encoding";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { BUNKER_PROGRAM } from "@/data";
import { epochNonce, readBunkerState } from "@/devnet/bunker-state";
import { hash, utf8 } from "@/devnet/bytes";
import { confirmRevocation, type SubmittedRevocation } from "@/devnet/revocation";
import { landedTransaction } from "@/devnet/rpc";

vi.mock("@/devnet/rpc", () => ({ landedTransaction: vi.fn() }));
vi.mock("@/devnet/bunker-state", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/bunker-state")>()),
  readBunkerState: vi.fn(),
}));

const NONCE_BYTES = new Uint8Array(32).fill(1);
const OWNER_SIGNATURE = new Uint8Array(64).fill(2);
const receipt: SubmittedRevocation = {
  owner: "owner",
  ownerKind: 0,
  bunker: "bunker",
  vault: "vault",
  nonce: base58(NONCE_BYTES),
  ownerSignature: base58(OWNER_SIGNATURE),
  signature: "transaction",
  operation: { kind: "cancel" },
};

/// A cancel or scope instruction whose owner signed the raw text, or the off-chain message that
/// `envelope` heads.
async function landed(
  kind: "cancel" | "scope",
  account = receipt.vault,
  err: unknown = null,
  envelope: number[] = [],
  ownerKind = 0
) {
  const operation = (await hash(utf8(`global:${kind}`))).subarray(0, 8);
  const length = [envelope.length, 0, 0, 0];
  const signed = [ownerKind, 64, 0, 0, 0, ...OWNER_SIGNATURE];
  const data = base58(Uint8Array.from([...operation, 0, ...length, ...envelope, ...signed]));
  return {
    slot: 44,
    meta: { err },
    transaction: {
      signatures: [receipt.signature],
      message: {
        accountKeys: [BUNKER_PROGRAM, receipt.bunker, account],
        instructions: [{ programIdIndex: 0, accounts: [1, 2], data }],
      },
    },
  };
}

/// The next epoch hashes the SHA-256 of the owner's signature.
async function newEpoch() {
  const signature = await hash(OWNER_SIGNATURE);
  return hash(Uint8Array.from([...utf8("sdp-bunker/epoch"), ...NONCE_BYTES, ...signature]));
}

beforeEach(() => vi.resetAllMocks());

describe("revocation evidence", () => {
  it("requires the revocation transaction and the expected epoch", async () => {
    vi.mocked(landedTransaction).mockResolvedValue(await landed("cancel"));
    vi.mocked(readBunkerState).mockResolvedValue({
      bunker: receipt.bunker,
      vault: receipt.vault,
      epoch: await newEpoch(),
      scope: { mode: "open", entries: [] },
    });

    expect(await confirmRevocation(receipt)).toBe(receipt.signature);
    expect(readBunkerState).toHaveBeenCalledWith(receipt, receipt.owner, 44);
  });

  it("requires the owner's kind in the signature of an ML-DSA-44 owner's cancel", async () => {
    const mlDsa44 = { ...receipt, ownerKind: 1 } as const;
    vi.mocked(readBunkerState).mockResolvedValue({
      bunker: receipt.bunker,
      vault: receipt.vault,
      epoch: await newEpoch(),
      scope: { mode: "open", entries: [] },
    });

    vi.mocked(landedTransaction).mockResolvedValue(
      await landed("cancel", receipt.vault, null, [], 1)
    );
    expect(await confirmRevocation(mlDsa44)).toBe(receipt.signature);

    vi.mocked(landedTransaction).mockResolvedValue(await landed("cancel"));
    await expect(confirmRevocation(mlDsa44)).rejects.toThrow(
      "does not contain the signed revocation"
    );
  });

  it("accepts a cancel whose owner signed an off-chain message", async () => {
    const envelope = [1, 1, ...new Uint8Array(32).fill(9)];
    vi.mocked(landedTransaction).mockResolvedValue(
      await landed("cancel", receipt.vault, null, envelope)
    );
    vi.mocked(readBunkerState).mockResolvedValue({
      bunker: receipt.bunker,
      vault: receipt.vault,
      epoch: await newEpoch(),
      scope: { mode: "open", entries: [] },
    });

    expect(await confirmRevocation(receipt)).toBe(receipt.signature);
  });

  it("keeps a withheld transaction unconfirmed", async () => {
    vi.mocked(landedTransaction).mockRejectedValue(new Error("it did not confirm in time"));

    await expect(confirmRevocation(receipt)).rejects.toThrow("did not confirm");
    expect(readBunkerState).not.toHaveBeenCalled();
  });

  it("rejects a failed transaction", async () => {
    vi.mocked(landedTransaction).mockResolvedValue(
      await landed("cancel", receipt.vault, { error: "failed" })
    );

    await expect(confirmRevocation(receipt)).rejects.toThrow("rejected");
    expect(readBunkerState).not.toHaveBeenCalled();
  });

  it("rejects a successful transaction for another vault", async () => {
    vi.mocked(landedTransaction).mockResolvedValue(await landed("cancel", "different vault"));

    await expect(confirmRevocation(receipt)).rejects.toThrow("does not contain");
    expect(readBunkerState).not.toHaveBeenCalled();
  });

  it("requires the scope after the approved edit", async () => {
    vi.mocked(landedTransaction).mockResolvedValue(await landed("scope"));
    vi.mocked(readBunkerState).mockResolvedValue({
      bunker: receipt.bunker,
      vault: receipt.vault,
      epoch: await newEpoch(),
      scope: { mode: "open", entries: [] },
    });

    await expect(
      confirmRevocation({
        ...receipt,
        operation: { kind: "scope", expected: { mode: "scoped", names: ["org:example.com"] } },
      })
    ).rejects.toThrow("scope does not match");
    expect(await epochNonce(await newEpoch())).not.toBe(receipt.nonce);
  });
});
