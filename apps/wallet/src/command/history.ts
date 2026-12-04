// The commands that landed, newest first, kept in this browser. Storage can be missing or refuse
// access, so every read and write fails soft and the box works without history.

const KEY = "bunker-wallet.command-history";
export const HISTORY_LIMIT = 50;

/// The history with `command` added first. A repeat moves to the front.
export function withCommand(history: string[], command: string): string[] {
  const trimmed = command.trim();
  if (trimmed === "") return history;

  return [trimmed, ...history.filter((entry) => entry !== trimmed)].slice(0, HISTORY_LIMIT);
}

/// The entry index after one step back (`1`, ArrowUp) or forward (`-1`, ArrowDown). `-1` is the
/// command being typed.
export function browse(history: string[], index: number, step: 1 | -1): number {
  return Math.max(-1, Math.min(history.length - 1, index + step));
}

/// The stored history, or none when storage is missing, refuses access or holds something else.
export function parseHistory(stored: string | null): string[] {
  if (stored === null) return [];

  try {
    const value: unknown = JSON.parse(stored);
    return Array.isArray(value)
      ? value.filter((entry): entry is string => typeof entry === "string").slice(0, HISTORY_LIMIT)
      : [];
  } catch {
    return [];
  }
}

export function loadHistory(): string[] {
  try {
    return parseHistory(localStorage.getItem(KEY));
  } catch {
    return [];
  }
}

export function saveHistory(history: string[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(history));
  } catch {
    // The history stays in memory for this page.
  }
}
