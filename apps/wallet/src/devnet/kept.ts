// Facts that this browser keeps for a time, such as a token's name. A read fills each one again after
// it expires. Storage can be blocked or cleared, so every fact can also come from its read.

import { z } from "zod";

const Kept = z.object({ until: z.number(), value: z.unknown() });

/// The value kept under `key`, or `null` when there is none, it expired, or it has another shape.
export function keptValue<T>(key: string, schema: z.ZodType<T>): T | null {
  try {
    const kept = Kept.safeParse(JSON.parse(localStorage.getItem(key) ?? "null"));
    if (!kept.success || kept.data.until < Date.now()) return null;

    const value = schema.safeParse(kept.data.value);
    return value.success ? value.data : null;
  } catch {
    return null;
  }
}

export function keepValue(key: string, value: unknown, forMs: number): void {
  try {
    localStorage.setItem(key, JSON.stringify({ until: Date.now() + forMs, value }));
  } catch {
    // The page reads the fact again after a reload.
  }
}
