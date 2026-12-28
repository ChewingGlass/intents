// What the registry offers this vault: each interface with an approved implementation, its
// definition, the approved implementations, and the organizations' lists that suggest values.

import type { ImplementationInput, InterfaceDefinition, LabelEntry } from "@intents/client/service";

import type { NamedValue } from "./named-values";

/// `inputs` are the implementation's own inputs, which the command offers as options.
export interface OfferedImplementation {
  id: string;
  version: string;
  inputs?: readonly ImplementationInput[];
}

export interface Offered {
  /// Each offered interface's definition, by id without a version, read interfaces too.
  definitions: ReadonlyMap<string, InterfaceDefinition>;
  /// The approved implementations of each interface, by the interface's id.
  implementations: ReadonlyMap<string, readonly OfferedImplementation[]>;
  /// The entries of each organization list that an interface names in `suggestions`.
  lists: ReadonlyMap<string, readonly LabelEntry[]>;
  /// Every organization that the registry lists, for the person to pick from.
  organizations: string[];
  /// The organizations whose definitions the page offers, the highest ranked first. Two of them can
  /// publish one verb, and the parse then prefers the higher-ranked one's reading (`parse.ts`).
  chosen?: readonly string[];
  /// The values that a text input of each label kind takes, which the page reads, such as the
  /// publishers that the registry lists.
  named?: ReadonlyMap<string, readonly NamedValue[]>;
}

export const NOTHING_OFFERED: Offered = {
  definitions: new Map(),
  implementations: new Map(),
  lists: new Map(),
  organizations: [],
};

/// "solana.org/token.transfer@1.0.0" as "solana.org/token.transfer".
export function withoutVersion(reference: string): string {
  return reference.split("@")[0] ?? reference;
}

/// The labels of the entries of `kind` in the chosen organizations' lists, by address. The first list
/// that labels an address wins.
export function labelsOfKind(offered: Offered, kind: string): Map<string, string> {
  const entries = [...offered.lists.values()].flat().filter((entry) => entry.kind === kind);

  return new Map(entries.reverse().map((entry) => [entry.address, entry.label]));
}
