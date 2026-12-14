// The service routes that the intents client does not wrap: the Vector wallet routes and the
// wallet history. A refusal throws a `ServiceError`, which `serviceCall` turns into a failure.

import { ServiceError } from "@sdp/intents-client/service";
import { z } from "zod";

import { SERVICE_URL } from "@/devnet/config";

const ErrorBody = z.object({
  error: z.object({ code: z.string(), message: z.string(), details: z.unknown() }),
});

async function answer<T>(response: Response, schema: z.ZodType<T>): Promise<T> {
  const body: unknown = await response.json().catch(() => null);
  if (!response.ok) {
    const refused = ErrorBody.safeParse(body);
    throw new ServiceError(
      response.status,
      refused.success ? refused.data.error.code : "unknown",
      refused.success ? refused.data.error.message : `The service answered ${response.status}.`,
      refused.success ? refused.data.error.details : null
    );
  }

  return schema.parse(body);
}

export async function servicePost<T>(
  path: string,
  body: unknown,
  schema: z.ZodType<T>
): Promise<T> {
  return answer(
    await fetch(`${SERVICE_URL}${path}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }),
    schema
  );
}

export async function serviceGet<T>(path: string, schema: z.ZodType<T>): Promise<T> {
  return answer(await fetch(`${SERVICE_URL}${path}`), schema);
}
