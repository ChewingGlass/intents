// The console preserves the canonical message sections and lines.

import { ADDRESS_IN_TEXT } from "@sdp/intents-client/encoding";
import type { Wallet } from "@/api";
import type { Suggestion } from "@/labels";
import { nameOf } from "@/names";

export type Token = { text: string } | { address: string; name: string | null };

/// Each part of `text`, with an address as its own token.
export function tokens(text: string, wallets: Wallet[], entries: Suggestion[]): Token[] {
  return text
    .split(ADDRESS_IN_TEXT)
    .filter((part) => part !== "")
    .map((part) =>
      ADDRESS_IN_TEXT.test(part) && part.length >= 32
        ? { address: part, name: nameOf(part, wallets, entries) }
        : { text: part }
    );
}

/// Blank lines separate sections. Single line breaks separate fields within a section.
export function sections(message: string): string[][] {
  return message.split("\n\n").map((section) => section.split("\n"));
}
