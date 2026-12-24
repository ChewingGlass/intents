// Facts that this browser keeps for a time, such as a token's name. A read fills each one again after
// it expires. Storage can be blocked or cleared, so every fact can also come from its read.

import { persisted } from "@intents/client/persisted";
import { z } from "zod";

const Kept = z.object({ until: z.number(), value: z.unknown() });

/// The value kept under `key`, or `null` when there is none, it expired, or it has another shape.
export function keptValue<T>(key: string, schema: z.ZodType<T>): T | null {
  const kept = persisted(key, Kept).read();
  if (kept === null || kept.until < Date.now()) return null;

  const value = schema.safeParse(kept.value);
  return value.success ? value.data : null;
}

export function keepValue(key: string, value: unknown, forMs: number): void {
  persisted(key, Kept).write({ until: Date.now() + forMs, value });
}
