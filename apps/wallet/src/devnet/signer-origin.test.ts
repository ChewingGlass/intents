import { describe, expect, it } from "vitest";

import { SIGNER_ORIGIN } from "@/devnet/config";
import { type SignerOriginOf, signerRpId } from "@/devnet/signer-origin";

describe("signerRpId", () => {
  it("lets the wallet's origin sign on devnet", () => {
    expect(signerRpId("devnet", { kind: "walletOrigin" }, "wallet.example")).toBe("wallet.example");
    expect(signerRpId("devnet", SIGNER_ORIGIN, "localhost")).toBe("localhost");
  });

  it("refuses a mainnet signer whose relying party the wallet's origin can use", () => {
    const own = { kind: "separate", rpId: "wallet.example" } as const;
    const parent = { kind: "separate", rpId: "example" } as const;

    expect(() => signerRpId("mainnet", { kind: "walletOrigin" }, "wallet.example")).toThrow();
    expect(() => signerRpId("mainnet", own, "wallet.example")).toThrow();
    expect(() => signerRpId("mainnet", parent, "wallet.example")).toThrow();
  });

  it("accepts a separate signer origin on mainnet", () => {
    const signer = { kind: "separate", rpId: "signer.example" } as const;

    expect(signerRpId("mainnet", signer, "wallet.example")).toBe("signer.example");
  });

  it("types a mainnet signer origin as a separate one", () => {
    // @ts-expect-error The wallet's own origin cannot sign on mainnet.
    const walletOrigin: SignerOriginOf<"mainnet"> = { kind: "walletOrigin" };

    expect(walletOrigin.kind).toBe("walletOrigin");
  });
});
