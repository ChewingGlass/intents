// The addresses of a plan that what the owner signs prints in full, from the plan's inputs, its
// measured outputs, and the implementation's names that the text prints. A label must land in its
// own text first, because every step of a text renders with the book before the first step.

import type { ImplementationInput, InterfaceInput } from "@intents/client/service";
import type { CommandContext } from "@intents/command/context";
import { isAddress } from "@intents/command/model/addresses";
import type { Holding } from "@intents/command/model/holdings";
import { capitalized, referencedOutput, words } from "@intents/command/model/inputs";
import { type Offered, withoutVersion } from "@intents/command/model/offered";
import { rowActions } from "@intents/command/row-actions";

import type { WalletState } from "@/data";
import type { ReadyPreview } from "@/Flow";
import { type ShownName, shownName } from "@/names";

/// What an address is in the action.
export type AddressRole =
  | { kind: "input"; name: string; labelKind: string | null; mint: boolean }
  | { kind: "output"; name: string }
  | { kind: "named"; label: string }
  | { kind: "added" };

type Unnamed = Extract<ShownName, { kind: "unnamed" | "suggested" }>;

export interface UnnamedAddress {
  address: string;
  role: AddressRole;
  shown: Unnamed;
  /// The name that the form starts with, or "" when nothing suggests one.
  suggestion: string;
  /// The kind that the label keeps in the book.
  bookKind: string;
}

export interface UnnamedContext {
  wallet: Pick<WalletState, "book" | "offered" | "holdings" | "siblings" | "self">;
  offered: Offered;
  /// The tokens that name a mint besides the vault's, such as the ones that the plan adds.
  holdings: readonly Holding[];
  /// The interface of the action that names an address on this page, or null when the page cannot
  /// sign a label change.
  naming: string | null;
}

type PlannedNames = Pick<ReadyPreview, "planned" | "newKeys">;

interface Found {
  address: string;
  role: AddressRole;
}

const MINT_KIND = "mint";
const DEFAULT_KIND = "wallet";

const typeName = (type: InterfaceInput["type"]) => (typeof type === "string" ? type : type.array);

const addressesIn = (value: unknown): string[] =>
  (Array.isArray(value) ? value : [value]).filter(
    (item): item is string => typeof item === "string" && isAddress(item)
  );

function inputsOf(intent: PlannedNames["planned"]["intents"][number], offered: Offered) {
  const id = withoutVersion(intent.interface);
  const implementation = withoutVersion(intent.implementation);
  const own = offered.implementations.get(id)?.find((offer) => offer.id === implementation);
  const stated: readonly (InterfaceInput | ImplementationInput)[] = [
    ...(offered.definitions.get(id)?.inputs ?? []),
    ...(own?.inputs ?? []),
  ];

  return Object.entries(intent.inputs).flatMap(([name, value]): Found[] => {
    const input = stated.find((candidate) => candidate.name === name);
    if (input !== undefined && "new" in input && input.new === true) return [];

    const labelKind = input?.labelKind ?? null;
    const mint = input !== undefined && typeName(input.type) === "mint";
    const role: AddressRole = { kind: "input", name, labelKind, mint };
    return addressesIn(value).map((address) => ({ address, role }));
  });
}

/// The mint of each measured output, by the output that the amount names, such as `shareMint`.
function outputsOf(planned: PlannedNames["planned"], offered: Offered): Found[] {
  return planned.intents.flatMap((intent, position) => {
    const measured = offered.definitions.get(withoutVersion(intent.interface))?.measuredOutputs;
    return (planned.preview.measuredMints[position] ?? []).map(({ output, mint }) => {
      const amount = measured?.find((candidate) => candidate.name === output)?.display?.amount;
      const named = amount !== undefined && "mint" in amount ? referencedOutput(amount.mint) : null;
      return { address: mint, role: { kind: "output", name: named ?? output } };
    });
  });
}

/// An implementation's name prints beside its address, as `<address> ("Kamino Lend shares")`.
const NAMED_ADDRESS = /([1-9A-HJ-NP-Za-km-z]{32,44}) \("((?:[^"\\]|\\.)*)"\)/g;

function namedOf(text: string): Found[] {
  return [...text.matchAll(NAMED_ADDRESS)].flatMap(([, address = "", label = ""]) =>
    isAddress(address)
      ? [{ address, role: { kind: "named", label: label.replace(/\\(.)/g, "$1") } }]
      : []
  );
}

function listKind(address: string, offered: Offered): string | undefined {
  return [...offered.lists.values()].flat().find((entry) => entry.address === address)?.kind;
}

function bookKind(address: string, roles: readonly AddressRole[], offered: Offered): string {
  const stated = roles.flatMap((role) =>
    role.kind === "input" && role.labelKind !== null ? [role.labelKind] : []
  );
  const mint = roles.some(
    (role) =>
      role.kind === "output" || role.kind === "added" || (role.kind === "input" && role.mint)
  );

  return listKind(address, offered) ?? stated[0] ?? (mint ? MINT_KIND : DEFAULT_KIND);
}

/// One row for each address of `found` that the book does not name, in the order found.
function unnamedRows(found: readonly Found[], context: UnnamedContext): UnnamedAddress[] {
  const addresses = [...new Set(found.map((entry) => entry.address))];

  return addresses.flatMap((address): UnnamedAddress[] => {
    const shown = shownName(address, context.wallet, context.holdings);
    if (shown.kind === "native" || shown.kind === "book") return [];

    const roles = found.filter((entry) => entry.address === address).map((entry) => entry.role);
    const [role] = roles;
    if (role === undefined) return [];

    const named = roles.find((each) => each.kind === "named");
    const suggestion =
      shown.kind === "suggested" ? shown.label : named?.kind === "named" ? named.label : "";
    return [
      { address, role, shown, suggestion, bookKind: bookKind(address, roles, context.offered) },
    ];
  });
}

/// The addresses that the planned text prints in full and the person can name before signing. A
/// plan that names addresses itself offers none, and nor does a page that cannot sign a label.
export function unnamedOf(preview: PlannedNames, context: UnnamedContext): UnnamedAddress[] {
  const { naming, offered } = context;
  const { text } = preview.planned;
  // A schedule's text prints the action's own text, so the action's inputs are what it names.
  const intents = preview.planned.delayed?.intents ?? preview.planned.intents;
  if (naming === null || intents.some((intent) => withoutVersion(intent.interface) === naming))
    return [];

  const created = new Set(preview.newKeys.map((key) => key.address));
  const printed = (found: Found[]) => found.filter((entry) => text.text.includes(entry.address));
  const found = [
    ...printed(intents.flatMap((intent) => inputsOf(intent, offered))),
    ...outputsOf(preview.planned, offered),
    ...namedOf(text.text),
  ];

  return unnamedRows(
    found.filter((entry) => !created.has(entry.address)),
    context
  );
}

/// What the landed card offers to name: the plan's addresses that still have no name, then each
/// token that the landing added, which now has an account of its own.
export function landedUnnamed(
  signed: PlannedNames,
  added: readonly Holding[],
  context: UnnamedContext
): UnnamedAddress[] {
  const planned = unnamedOf(signed, context);
  if (context.naming === null) return [];

  const tokens = added.map(
    (holding): Found => ({ address: holding.mint, role: { kind: "added" } })
  );
  const more = unnamedRows(tokens, context).filter(
    (row) => !planned.some((entry) => entry.address === row.address)
  );
  return [...planned, ...more];
}

/// The interface of the first offered action that names the vault's address, or null on a page
/// that offers none, such as a multisig's.
export function namingInterface(context: CommandContext): string | null {
  const row = { kind: "address" as const, address: context.wallet.vault, name: null };
  return rowActions(row, context).find((offered) => offered.names)?.action.id ?? null;
}

/// The role in plain words, such as "Share token" or "Vault".
export function roleText(role: AddressRole): string {
  switch (role.kind) {
    case "input":
      return role.labelKind !== null && role.labelKind !== MINT_KIND
        ? capitalized(role.labelKind.replace(/\./g, " "))
        : tokenWords(role.name, role.mint || role.labelKind === MINT_KIND);
    case "output":
      return tokenWords(role.name, true);
    case "named":
      return `"${role.label}" in what you sign`;
    case "added":
      return "New token";
  }
}

function tokenWords(name: string, mint: boolean): string {
  const named = words(name).replace(/\bmint\b/g, "token");
  return capitalized(mint && !/\btoken\b/.test(named) ? `${named} token` : named);
}
