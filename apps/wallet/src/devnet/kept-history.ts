// The command history, kept in this browser. Storage can be missing or refuse access, so every read
// and write fails soft and the box works without history.

import { parseHistory } from "@sdp/intents-command/history";

const KEY = "bunker-wallet.command-history";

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
