// The chain's time, as the verifier enforces a text's window. The service sets `Valid:` from the
// Clock sysvar, which can run behind wall time. The page reads the same sysvar from its own RPC and
// keeps the offset, so a countdown and a late-signature check use the chain's time.

import { fromBase64 } from "@intents/client/encoding";

import { accountInfo } from "@/devnet/rpc";

const CLOCK_SYSVAR = "SysvarC1ock11111111111111111111111111111111";
const UNIX_TIMESTAMP_OFFSET = 32;
const CLOCK_BYTES = 40;

/// Chain time is read again at most this often while a preview is open.
export const CLOCK_REFRESH_MS = 45_000;

/// `chain unix seconds - wall unix seconds` at the last good read. `null` before one, and after a
/// read that failed.
let offsetSeconds: number | null = null;
let lastReadMs = Number.NEGATIVE_INFINITY;

/// The Clock sysvar's `unix_timestamp`, or `null` when the data does not hold one.
export function unixTimestampOf(data: Uint8Array): number | null {
  if (data.length < CLOCK_BYTES) return null;

  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const seconds = Number(view.getBigInt64(UNIX_TIMESTAMP_OFFSET, true));

  return Number.isSafeInteger(seconds) && seconds > 0 ? seconds : null;
}

/// Reads the chain's time and stores its offset to wall time. A failed read clears the offset, so
/// the page shows no countdown and never one that is wrong. It never throws.
export async function syncChainClock(): Promise<void> {
  lastReadMs = Date.now();

  try {
    const account = await accountInfo(CLOCK_SYSVAR);
    const chainUnix = account === null ? null : unixTimestampOf(fromBase64(account.data[0]));
    offsetSeconds = chainUnix === null ? null : chainUnix - Date.now() / 1000;
  } catch {
    offsetSeconds = null;
  }
}

/// Reads the chain's time again when the last read is older than `CLOCK_REFRESH_MS`.
export async function refreshChainClock(): Promise<void> {
  if (Date.now() - lastReadMs >= CLOCK_REFRESH_MS) await syncChainClock();
}

/// The chain's time in milliseconds, or `null` when the offset is unknown.
export const chainNowMs = (): number | null =>
  offsetSeconds === null ? null : Date.now() + offsetSeconds * 1000;

/// Chain time when known, else wall time. Only for a check that must not block on the clock.
export const chainOrWallNowMs = (): number => chainNowMs() ?? Date.now();

/// Test hook: sets the offset directly.
export function setChainOffsetForTest(seconds: number | null): void {
  offsetSeconds = seconds;
  lastReadMs = Date.now();
}
