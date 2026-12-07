// The relay's fee and the validity window of a bunker text, read from the lines that the bunker's
// text format writes (`crates/bunker-text`). The page shows them beside the text, which states them.

const RELAY = /^Relay: (.+) to \S+$/m;
const RENT = /^Rent: up to (\d+(?:\.\d+)? SOL) from your vault$/m;
const VALID =
  /^Valid: (\d{4}-\d{2}-\d{2}) (\d{2}:\d{2}:\d{2}) to (?:(\d{4}-\d{2}-\d{2}) )?(\d{2}:\d{2}:\d{2}) UTC$/m;

/// The fee that the vault pays the relay, such as `0.000005 SOL`, or null for a text with none.
export function relayFee(text: string): string | null {
  return RELAY.exec(text)?.[1] ?? null;
}

export function rentCap(text: string): string | null {
  return RENT.exec(text)?.[1] ?? null;
}

/// How many whole minutes the text stays valid, or null for a text with no window.
export function validMinutes(text: string): number | null {
  const [, fromDate, fromTime, toDate, toTime] = VALID.exec(text) ?? [];
  if (fromDate === undefined || fromTime === undefined || toTime === undefined) return null;

  const from = Date.parse(`${fromDate}T${fromTime}Z`);
  const to = Date.parse(`${toDate ?? fromDate}T${toTime}Z`);
  return Math.round((to - from) / 60_000);
}
