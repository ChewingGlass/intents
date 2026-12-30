// A repeating period as it reads after "every", such as "every day" or "every 2 hours".

import { durationText, type TimeUnit } from "@intents/command/model/durations";

/// `value` of `unit` in the largest unit that holds it whole, without the count when it is one.
export function periodText(value: bigint, unit: TimeUnit): string {
  const text = durationText(value, unit);

  return text.startsWith("1 ") ? text.slice(2) : text;
}
