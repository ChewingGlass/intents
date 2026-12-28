// The world of a generated walk: the saved world's wallet and lists, with the tree's definitions.
// The vault holds a large amount of every token that a list names, so an example's amount never
// exceeds what it holds. A position, a multisig and a proposal that an example names are held too.

import type { InterfaceDefinition } from "@intents/client/service";

import type { CommandContext, Scope } from "#/context";
import { NO_LOOKUPS } from "#/lookups";
import { actionsIn } from "#/model/actions";
import { isAddress, short } from "#/model/addresses";
import type { Holding } from "#/model/holdings";
import { SCOPE_LABEL_KIND } from "#/model/live";
import type { Offered } from "#/model/offered";
import { namesProposal } from "#/model/proposals";
import type { CommandWallet, HeldPosition, Multisig } from "#/model/wallet";
import { NO_PROBES } from "#/probes";
import { NO_QUOTES } from "#/quotes";
import type { DefinitionsTree, Example } from "./tree";
import type { World } from "./world";

const SOL_MINT = "11111111111111111111111111111111";
const SOL_DECIMALS = 9;
/// The decimals of a listed mint that the saved world does not hold.
const LISTED_DECIMALS = 6;
const HELD_AMOUNT = 1_000_000;
const DEFAULT_ORGANIZATIONS = ["solana.org", "chewing.glass"];
// biome-ignore lint/security/noSecrets: a fixed address with no key, for a walk's multisig.
const MULTISIG = "5cKwR3pcxJE1AfXbjN9ZGxbsHVPsdNn4q5hbqbtHPyvD";
// biome-ignore lint/security/noSecrets: a fixed address with no key, for a walk's multisig vault.
const MULTISIG_VAULT = "4f7hDuvjjrcgZWEP3VzYgn3QRtvC9e1SwxbkpCU9o5Pr";
// biome-ignore lint/security/noSecrets: a fixed address with no key, for the walk's Vector account.
const VECTOR_ACCOUNT = "6cuXPRvrzWe27jcc8UJs48oHmvBMjRDYY3AZhucYxSHy";

/// Names a typed value as an address: a mint, a listed or book label, a position or a multisig.
export interface Names {
  address: (typed: string) => string | undefined;
  decimals: (mint: string) => number;
}

export interface ExampleWorld {
  context: CommandContext;
  names: Names;
}

function held(mint: string, symbol: string, decimals: number): Holding {
  const units = 10n ** BigInt(decimals) * BigInt(HELD_AMOUNT);
  return { mint, symbol, name: symbol, decimals, amount: HELD_AMOUNT, units: units.toString() };
}

/// What the vault holds: the saved world's tokens, and each other mint that the example names in a
/// mint input or an output, by a list's label or by the address that a person pastes, or that an
/// amount display names by its address.
function holdingsOf(world: World, definition: InterfaceDefinition, example: Example): Holding[] {
  const own = world.wallet.holdings.map((holding) =>
    held(holding.mint, holding.symbol, holding.decimals)
  );
  const listed = [...world.offered.lists.values()].flat().filter((entry) => entry.kind === "mint");
  const literalUnits = definition.inputs.flatMap((input) => {
    const unit = input.display?.amount;
    return unit !== undefined && "mint" in unit && isAddress(unit.mint) ? [unit.mint] : [];
  });
  const added = definition.inputs
    .filter((input) => input.type === "mint" && (input.labelKind ?? "mint") === "mint")
    .map((input) => example.inputs[input.name])
    .concat(Object.values(example.outputs ?? {}), literalUnits)
    .flatMap((value) => {
      if (typeof value !== "string") return [];

      const entry = listed.find((one) => one.label.toLowerCase() === value.toLowerCase());
      const mint = entry?.address ?? (isAddress(value) ? value : undefined);
      return mint === undefined ? [] : [{ mint, symbol: entry?.label ?? short(mint) }];
    })
    .filter((entry, at, all) => all.findIndex((other) => other.mint === entry.mint) === at)
    .filter((entry) => !own.some((holding) => holding.mint === entry.mint))
    .map((entry) =>
      held(entry.mint, entry.symbol, entry.mint === SOL_MINT ? SOL_DECIMALS : LISTED_DECIMALS)
    );

  return [...own, ...added];
}

/// A held position for each base58 value of an input whose kind is a position, such as a liquidity
/// position's mint.
function positionsOf(definition: InterfaceDefinition, example: Example): HeldPosition[] {
  return definition.inputs.flatMap((input) => {
    const value = example.inputs[input.name];
    const kind = input.labelKind;
    if (input.type !== "mint" || kind === undefined || kind === "mint") return [];
    if (typeof value !== "string" || !isAddress(value)) return [];

    return [{ mint: value, labelKind: kind, label: "Example position", detail: "" }];
  });
}

function multisigOf(definition: InterfaceDefinition, example: Example, holdings: Holding[]) {
  const named = definition.inputs.find((input) => input.labelKind === SCOPE_LABEL_KIND);
  const value = named === undefined ? undefined : example.inputs[named.name];
  const proposals = definition.inputs.flatMap((input) => {
    const index = example.inputs[input.name];
    if (!namesProposal({ labelKind: input.labelKind ?? null }) || typeof index !== "string")
      return [];

    return [{ index, description: "an example proposal", approvals: [] }];
  });
  const multisig: Multisig = {
    name: typeof value === "string" ? value : "Team",
    address: MULTISIG,
    vault: MULTISIG_VAULT,
    threshold: 2,
    holdings,
    proposals,
  };

  return multisig;
}

function offeredOf(world: World, tree: DefinitionsTree, organizations: string[]): Offered {
  const chosen = [...tree.interfaces.values()].filter((entry) =>
    organizations.includes(entry.definition.id.split("/")[0] ?? "")
  );

  return {
    definitions: new Map(chosen.map((entry) => [entry.definition.id, entry.definition])),
    implementations: new Map(chosen.map((entry) => [entry.definition.id, entry.approved])),
    lists: world.offered.lists,
    organizations: world.offered.organizations,
  };
}

function namesOf(wallet: CommandWallet, offered: Offered): Names {
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  const listed = [...offered.lists.values()].flat();

  return {
    address: (typed) => {
      if (isAddress(typed)) return typed;

      return (
        wallet.holdings.find((holding) => same(holding.symbol, typed))?.mint ??
        listed.find((entry) => same(entry.label, typed))?.address ??
        wallet.book.find((entry) => same(entry.name, typed))?.address ??
        wallet.multisigs.find((multisig) => same(multisig.name, typed))?.address
      );
    },
    decimals: (mint) => wallet.holdings.find((holding) => holding.mint === mint)?.decimals ?? 0,
  };
}

/// The context of one example of `definition`: its organization and chewing.glass offered, and a
/// multisig's page when a multisig's page offers the action.
export function exampleWorld(
  world: World,
  tree: DefinitionsTree,
  definition: InterfaceDefinition,
  example: Example
): ExampleWorld {
  const organization = definition.id.split("/")[0] ?? "solana.org";
  const offered = offeredOf(world, tree, [...new Set([...DEFAULT_ORGANIZATIONS, organization])]);
  const holdings = holdingsOf(world, definition, example);
  const multisig = multisigOf(definition, example, holdings);
  const wallet: CommandWallet = {
    ...world.wallet,
    vectorAccount: VECTOR_ACCOUNT,
    holdings,
    positions: positionsOf(definition, example),
    multisigs: [multisig],
    offered,
  };
  const inMultisig = actionsIn(offered, "multisig").some((action) => action.id === definition.id);
  const scope: Scope = inMultisig ? { kind: "multisig", name: multisig.name } : { kind: "wallet" };
  const context: CommandContext = {
    wallet,
    offered,
    scope,
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };

  return { context, names: namesOf(wallet, offered) };
}
