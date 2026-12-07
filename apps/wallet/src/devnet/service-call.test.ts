import { ServiceError } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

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
});
