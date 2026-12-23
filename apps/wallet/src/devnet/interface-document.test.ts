import { describe, expect, it } from "vitest";
import { interfaceDocument } from "@/devnet/interface-document";

describe("interfaceDocument", () => {
  it("keeps the rank of an input, which orders its suggestions", () => {
    const read = interfaceDocument({
      id: "chewing.glass/token.swap",
      version: "1.0.0",
      inputs: [{ name: "minOutput", type: "tokenAmount", rank: "higher" }],
      outputs: [],
      display: "Swap",
      postConditions: [],
    });

    expect(read.inputs[0]?.rank).toBe("higher");
  });
});
