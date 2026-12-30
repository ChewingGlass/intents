import { expect, it, describe as suite } from "vitest";

import { BRANCHING_SERVICE_CODES, DevnetError, describe, isPreviewExpired } from "@/devnet/errors";

const refusedBy = (lines: string) =>
  describe({
    kind: "rpc",
    method: "sendTransaction",
    reason: `Transaction simulation failed: custom program error: 0x1: 2 log messages:\n${lines}`,
  });

suite("a refused transaction", () => {
  it("states the missing SOL", () => {
    expect(refusedBy("Transfer: insufficient lamports 5955480, need 6664960")).toBe(
      "The account that pays has 0.00595548 SOL, and this step needs 0.00666496 SOL. Add SOL to it, then try again."
    );
  });

  it("leaves out the program logs", () => {
    expect(refusedBy("Program failed")).toBe(
      "Devnet refused sendTransaction: Transaction simulation failed: custom program error: 0x1"
    );
  });
});

suite("the service errors that the wallet branches on", () => {
  const service = (code: string, message: string) =>
    ({ kind: "service", code, message, findings: [], logs: [], refusal: null }) as const;

  it("lists the codes that the service sets", () => {
    expect(BRANCHING_SERVICE_CODES).toEqual([
      "previewExpired",
      "relayUnavailable",
      "cancelUnpaid",
      "runFirst",
    ]);
  });

  it("reads an expired preview from the code, not from the message", () => {
    expect(isPreviewExpired(new DevnetError(service("previewExpired", "reworded")))).toBe(true);
    expect(isPreviewExpired(new DevnetError(service("plan", "the preview expired")))).toBe(false);
  });
});
