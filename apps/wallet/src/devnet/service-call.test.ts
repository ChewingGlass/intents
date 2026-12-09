import { ServiceError } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

import { DevnetError } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";

const REGISTRY = "Regi";

describe("serviceCall", () => {
  it("shows the program's own log line of a refused plan", async () => {
    const logs = [
      `Program ${REGISTRY} invoke [1]`,
      'Program log: add_labels: the list holds "bnkr", in some case, for another address',
      `Program ${REGISTRY} consumed 4021 of 1374910 compute units`,
      `Program ${REGISTRY} failed: custom program error: 0x17a7`,
    ];
    const refusal = new ServiceError(422, "plan", "the simulation failed", { logs });

    await expect(serviceCall(() => Promise.reject(refusal))).rejects.toThrow(
      [
        "the simulation failed",
        'Program log: add_labels: the list holds "bnkr", in some case, for another address',
        `Program ${REGISTRY} failed: custom program error: 0x17a7`,
      ].join("\n")
    );
  });

  it("keeps a builder's refusal code", async () => {
    const refusal = { code: "uncovered", message: "an instruction is outside every segment" };
    const refused = new ServiceError(422, "plan", "the builder refused", { refusal });

    const failure = await serviceCall(() => Promise.reject(refused)).catch((error: unknown) =>
      error instanceof DevnetError ? error.failure : null
    );

    expect(failure).toMatchObject({ kind: "service", code: "plan", refusal });
  });

  it("gives no refusal when no builder refused", async () => {
    const failed = new ServiceError(422, "plan", "the simulation failed", { logs: [] });

    const failure = await serviceCall(() => Promise.reject(failed)).catch((error: unknown) =>
      error instanceof DevnetError ? error.failure : null
    );

    expect(failure).toMatchObject({ kind: "service", refusal: null });
  });
});
