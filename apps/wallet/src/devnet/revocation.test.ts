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
  bunker: "bunker",
  vault: "vault",
  nonce: base58(NONCE_BYTES),
  ownerSignature: base58(OWNER_SIGNATURE),
  signature: "transaction",
  operation: { kind: "cancel" },
};

async function landed(kind: "cancel" | "scope", account = receipt.vault, err: unknown = null) {
  const operation = (await hash(utf8(`global:${kind}`))).subarray(0, 8);
  const data = base58(Uint8Array.from([...operation, 0, ...OWNER_SIGNATURE]));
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

async function newEpoch() {
  return hash(Uint8Array.from([...utf8("sdp-bunker/epoch"), ...NONCE_BYTES, ...OWNER_SIGNATURE]));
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
    expect(readBunkerState).toHaveBeenCalledWith(receipt.owner, 44);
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
