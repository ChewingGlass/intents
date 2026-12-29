// A duration that a person types in any time unit, for an integer input whose label kind names the
// input's own unit, such as `duration.seconds`. The intent takes the whole number in that unit, so
// the signed text stays exact. An input of `duration.slots` counts slots, and its default from a
// duration input converts at the wallet's measured slot time.

export type TimeUnit = "seconds" | "minutes" | "hours" | "days";

export const SLOTS_KIND = "duration.slots";

const SECONDS_PER: Record<TimeUnit, bigint> = {
  seconds: 1n,
  minutes: 60n,
  hours: 3_600n,
  days: 86_400n,
};

/// The largest unit first, for the text that names a duration.
const LARGEST_FIRST: readonly TimeUnit[] = ["days", "hours", "minutes", "seconds"];

const UNIT_WORDS: Readonly<Record<string, TimeUnit>> = {
  s: "seconds",
  sec: "seconds",
  secs: "seconds",
  second: "seconds",
  seconds: "seconds",
  m: "minutes",
  min: "minutes",
  mins: "minutes",
  minute: "minutes",
  minutes: "minutes",
  h: "hours",
  hr: "hours",
  hrs: "hours",
  hour: "hours",
  hours: "hours",
  d: "days",
  day: "days",
  days: "days",
};

const TIME_UNITS: readonly string[] = ["seconds", "minutes", "hours", "days"];

const isTimeUnit = (text: string): text is TimeUnit => TIME_UNITS.includes(text);

/// The unit of an input of `labelKind`, or `null` for an input that takes no duration.
export function durationUnit(labelKind: string | null): TimeUnit | null {
  const unit = labelKind?.startsWith("duration.") === true ? labelKind.slice(9) : "";

  return isTimeUnit(unit) ? unit : null;
}

export const unitOfWord = (word: string): TimeUnit | null => UNIT_WORDS[word.toLowerCase()] ?? null;

const NUMBER_AND_UNIT = /^(\d+)\s*([a-z]*)$/i;

/// The whole number of `unit` that `text` states, such as 7200 for "2 hours" in seconds. A bare
/// number is in `unit`. `null` for text that is no duration, or no whole number of `unit`.
export function durationIn(text: string, unit: TimeUnit): bigint | null {
  const match = NUMBER_AND_UNIT.exec(text.trim());
  const [, count = "", word = ""] = match ?? [];
  const typedUnit = word === "" ? unit : unitOfWord(word);
  if (match === null || typedUnit === null) return null;

  const seconds = BigInt(count) * SECONDS_PER[typedUnit];

  return seconds % SECONDS_PER[unit] === 0n ? seconds / SECONDS_PER[unit] : null;
}

/// `value` of `unit` in the largest unit that holds it whole, such as "2 hours".
export function durationText(value: bigint, unit: TimeUnit): string {
  const seconds = value * SECONDS_PER[unit];
  const shown =
    LARGEST_FIRST.find((one) => seconds % SECONDS_PER[one] === 0n && seconds >= SECONDS_PER[one]) ??
    unit;
  const count = seconds / SECONDS_PER[shown];

  return `${count} ${count === 1n ? shown.slice(0, -1) : shown}`;
}

/// The seconds of `value` of `unit`.
export const secondsOf = (value: bigint, unit: TimeUnit): bigint => value * SECONDS_PER[unit];
