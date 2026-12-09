import { base58, toBase64 } from "@sdp/intents-client/encoding";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { confirmExecution, type ExecutionReceipt } from "@/devnet/execution-receipt";
import { legacyMessage } from "@/devnet/legacy-message";
import { landedTransaction } from "@/devnet/rpc";
import { approveBunkerRelay } from "@/devnet/verifier";

vi.mock("@/devnet/rpc", () => ({ landedTransaction: vi.fn() }));
vi.mock("@/devnet/verifier", () => ({ approveBunkerRelay: vi.fn() }));

const feePayer = base58(new Uint8Array(32).fill(1));
const blockhash = base58(new Uint8Array(32).fill(2));
const signatureBytes = new Uint8Array(64).fill(3);
const signature = base58(signatureBytes);
const message = legacyMessage(feePayer, [], blockhash);
const receipt: ExecutionReceipt = {
  signature,
  approval: {
    owner: feePayer,
    vault: feePayer,
    signature: "owner-signature",
    commitment: "commitment",
  },
  feePayer,
  expectedMessage: message,
};

function wireReceipt(bytes: Uint8Array, err: unknown = null) {
  const wire = Uint8Array.from([1, ...signatureBytes, ...bytes]);
  return { meta: { err }, transaction: [toBase64(wire), "base64"] };
}

beforeEach(() => vi.resetAllMocks());

describe("the wallet execution receipt", () => {
  it("checks the landed bytes against the original authorization", async () => {
    vi.mocked(landedTransaction).mockResolvedValue(wireReceipt(message));
    vi.mocked(approveBunkerRelay).mockResolvedValue(null);

    await expect(confirmExecution(receipt)).rejects.toThrow("does not match the reviewed command");
    expect(approveBunkerRelay).toHaveBeenCalledWith(message, receipt.approval);
  });

  it("rejects a co-signed receipt for a different message", async () => {
    const changed = legacyMessage(feePayer, [], base58(new Uint8Array(32).fill(7)));
    vi.mocked(landedTransaction).mockResolvedValue(wireReceipt(changed));

    await expect(confirmExecution(receipt)).rejects.toThrow("returned a different transaction");
    expect(approveBunkerRelay).not.toHaveBeenCalled();
  });
});
