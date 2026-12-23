import { ServiceError } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { DevnetError } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";

const REGISTRY = "Regi";

describe("serviceCall", () => {
  it("shows the reason of a refused plan and keeps its failing log lines", async () => {
    const logs = [
      `Program ${REGISTRY} invoke [1]`,
      'Program log: add_labels: the list holds "bnkr", in some case, for another address',
      `Program ${REGISTRY} consumed 4021 of 1374910 compute units`,
      `Program ${REGISTRY} failed: custom program error: 0x17a7`,
    ];
    const refusal = new ServiceError(422, "plan", "The registry refused the plan", { logs });

    const error = await serviceCall(() => Promise.reject(refusal)).catch((error: unknown) => error);

    expect(error).toMatchObject({
      message: "The registry refused the plan",
      failure: {
        logs: [
          'Program log: add_labels: the list holds "bnkr", in some case, for another address',
          `Program ${REGISTRY} failed: custom program error: 0x17a7`,
        ],
      },
    });
  });

  it("keeps a builder's refusal code", async () => {
    const refusal = { code: "expired", message: "the expiry of the proposal has passed" };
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
