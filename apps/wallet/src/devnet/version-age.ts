// The minimum version age of a scope: how long a new version or a builder update waits before the
// bunker uses it. The registry stores it in slots. The time of a slot changes, so the page converts
// at the cluster's measured slot time, and every time that it shows is an estimate. A change of the
// stored unit changes only `estimatedSeconds` and `storedAge`.

import { useQuery } from "@tanstack/react-query";
import { z } from "zod";

import { rpc } from "@/devnet/rpc";

/// The cluster's measured time of one slot.
export interface SlotTime {
  secondsPerSlot: number;
}

const SAMPLES = 10;
const SECONDS_PER_HOUR = 3600;
const HOURS_PER_DAY = 24;

const Samples = z.array(z.object({ numSlots: z.number(), samplePeriodSecs: z.number() }));

/// The mean slot time of the cluster's last performance samples.
export async function readSlotTime(): Promise<SlotTime> {
  const samples = await rpc("getRecentPerformanceSamples", [SAMPLES], Samples);
  const slots = samples.reduce((total, sample) => total + sample.numSlots, 0);
  const seconds = samples.reduce((total, sample) => total + sample.samplePeriodSecs, 0);
  if (slots === 0 || seconds === 0) throw new Error("The cluster gave no performance sample.");

  return { secondsPerSlot: seconds / slots };
}

/// The slot time, `undefined` while it loads. It is read again every ten minutes.
export const useSlotTime = (): SlotTime | undefined =>
  useQuery({ queryKey: ["slot-time"], queryFn: readSlotTime, staleTime: 600_000 }).data;

/// The estimated seconds of a minimum that the registry stores as `stored`.
export const estimatedSeconds = (stored: number | bigint, slotTime: SlotTime): number =>
  Number(stored) * slotTime.secondsPerSlot;

/// The value that the registry stores for a minimum of `seconds`.
export const storedAge = (seconds: number, slotTime: SlotTime): number =>
  Math.round(seconds / slotTime.secondsPerSlot);

export const secondsOf = (days: number, hours: number): number =>
  (days * HOURS_PER_DAY + hours) * SECONDS_PER_HOUR;

const counted = (count: number, unit: string) => (count === 1 ? `1 ${unit}` : `${count} ${unit}s`);

/// `seconds` as days and hours, rounded to the hour, such as `2 days and 3 hours`.
export function durationText(seconds: number): string {
  const total = Math.round(seconds / SECONDS_PER_HOUR);
  const [days, hours] = [Math.floor(total / HOURS_PER_DAY), total % HOURS_PER_DAY];
  if (total === 0) return seconds > 0 ? "less than an hour" : "0 hours";
  if (days === 0) return counted(hours, "hour");

  return hours === 0
    ? counted(days, "day")
    : `${counted(days, "day")} and ${counted(hours, "hour")}`;
}

/// A stored minimum as an estimated time, such as `about 2 days`.
export const estimatedText = (stored: number | bigint, slotTime: SlotTime): string =>
  `about ${durationText(estimatedSeconds(stored, slotTime))}`;
