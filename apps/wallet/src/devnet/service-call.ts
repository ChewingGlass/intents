// A call to the intents service. A refusal becomes a `service` failure with the compiler's findings
// and the failing lines of the service's simulation, and keeps the message that the simulation ran.

import { ServiceError } from "@sdp/intents-client/service";
import { z } from "zod";

import { fail } from "@/devnet/errors";

/// The simulation lines that say why a plan failed.
const FAILURE_LINE = /failed|Error|Program log:/;
const LOG_LINES_SHOWN = 6;

const Details = z.object({
  findings: z.array(z.object({ message: z.string() })).optional(),
  logs: z.array(z.string()).optional(),
  message: z.string().optional(),
  refusal: z.object({ code: z.string(), message: z.string() }).optional(),
});

export async function serviceCall<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    if (!(error instanceof ServiceError)) throw error;

    const details = Details.safeParse(error.details);
    const findings = details.success
      ? (details.data.findings ?? []).map((finding) => finding.message)
      : [];
    const logs = details.success
      ? (details.data.logs ?? []).filter((line) => FAILURE_LINE.test(line)).slice(-LOG_LINES_SHOWN)
      : [];

    const simulated = details.success ? (details.data.message ?? null) : null;
    const refusal = details.success ? (details.data.refusal ?? null) : null;

    return fail(
      { kind: "service", code: error.code, message: error.message, findings, logs, refusal },
      simulated
    );
  }
}
