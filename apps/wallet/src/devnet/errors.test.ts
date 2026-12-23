import { expect, it, describe as suite } from "vitest";

import { describe } from "@/devnet/errors";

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
