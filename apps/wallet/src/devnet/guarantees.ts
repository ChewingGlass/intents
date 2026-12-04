// The guarantees of a planned intent: the interface's and the implementation's postconditions,
// filled with the request's own inputs. The chain checks these, so the page renders them from the
// registry and not from its own estimate. A published version never changes, so each document is
// fetched once.

import type { ImplementationDefinition, InterfaceDefinition } from "@sdp/intents-client/service";

import { contact, type WalletState } from "@/data";
import { service } from "@/devnet/config";
import type { IntentRequest } from "@/devnet/intent";
import { serviceCall } from "@/devnet/service-call";
import { reserveOfCollateral } from "@/positions";
import { SOL_MINT, tokenOfMint } from "@/tokens";

const interfaces = new Map<string, Promise<InterfaceDefinition>>();
const implementations = new Map<string, Promise<ImplementationDefinition>>();

function once<T>(cache: Map<string, Promise<T>>, key: string, load: () => Promise<T>): Promise<T> {
  const found = cache.get(key) ?? load();
  cache.set(key, found);

  return found;
}

/// The id and the version of `id@1.0.0`, or of `id@^1` resolved to the registry's shown version.
async function versionOf(reference: string): Promise<{ id: string; version: string }> {
  const [id = "", wanted = ""] = reference.split("@");
  if (!wanted.startsWith("^")) return { id, version: wanted };

  const registry = await serviceCall(() => service.registry());
  const listed = [...registry.interfaces, ...registry.implementations].find(
    (index) => index.id === id
  );

  return { id, version: listed?.shown ?? wanted.slice(1) };
}

/// A base-unit amount as a decimal with `decimals` places.
function decimal(units: string, decimals: number): string {
  if (!/^\d+$/.test(units)) return units;

  const padded = units.padStart(decimals + 1, "0");
  const whole = padded.slice(0, padded.length - decimals);
  const fraction = padded.slice(padded.length - decimals).replace(/0+$/, "");

  return fraction === "" ? whole : `${whole}.${fraction}`;
}

/// What the renderer names addresses with: the vault, its contacts and multisigs, and its tokens.
export type Naming = Pick<WalletState, "vault" | "book" | "multisigs" | "holdings">;

interface KnownToken {
  symbol: string;
  decimals: number;
}

/// A mint as the owner knows it. Only SOL, a Kamino Lend share and a listed token have a symbol: a
/// token's own metadata names it as its minter chose, so any other mint shows in full, with the
/// decimals that the vault's holding reads from the chain.
function tokenNamed(mint: string, wallet: Naming): KnownToken | undefined {
  if (mint === SOL_MINT) return { symbol: "SOL", decimals: 9 };

  const share = reserveOfCollateral(mint);
  if (share !== undefined) return { symbol: share.collateral, decimals: share.collateralDecimals };

  const listed = tokenOfMint(mint);
  if (listed !== undefined) return listed;

  const held = wallet.holdings.find((holding) => holding.mint === mint);
  return held === undefined ? undefined : { symbol: mint, decimals: held.decimals };
}

/// An address as the owner knows it: the vault, a contact, a listed token, or the whole address. A
/// shortened address can match another one that someone ground to look the same.
function nameOf(address: string, wallet: Naming): string {
  if (address === wallet.vault) return "your vault";

  return contact(address, wallet)?.name ?? tokenNamed(address, wallet)?.symbol ?? address;
}

/// The values a template names. `outputs` holds the outputs that the page knows before the plan,
/// such as a Kamino Lend reserve's share mint.
export interface KnownValues {
  inputs: Record<string, unknown>;
  outputs: Record<string, string>;
}

interface Filling {
  values: KnownValues;
  /// Each amount input's mint, as the reference that its display names, such as `{inputs.mint}`.
  amountMints: Map<string, string>;
  wallet: Naming;
}

const REFERENCE = /\{(inputs|outputs)\.(\w+)\}/g;
const AMOUNT_OF_MINT = /\{inputs\.(\w+)\} of (\{(?:inputs|outputs)\.\w+\})/g;

function referencedValue(reference: string, values: KnownValues): unknown {
  const [, kind, name = ""] = /^\{(inputs|outputs)\.(\w+)\}$/.exec(reference) ?? [];
  if (kind === "inputs") return values.inputs[name];

  return kind === "outputs" ? values.outputs[name] : undefined;
}

function mintToken(reference: string | undefined, filling: Filling): KnownToken | undefined {
  const mint = reference === undefined ? undefined : referencedValue(reference, filling.values);

  return typeof mint === "string" ? tokenNamed(mint, filling.wallet) : undefined;
}

/// An address by its name, or any other text as it is.
function shownText(value: string, filling: Filling): string {
  return value.length > 30 ? nameOf(value, filling.wallet) : value;
}

function show(name: string, filling: Filling): string {
  const value = filling.values.inputs[name];
  if (Array.isArray(value)) {
    const named = value.map((item) =>
      typeof item === "string" ? shownText(item, filling) : String(item)
    );
    return named.join(", ");
  }

  if (typeof value !== "string") return JSON.stringify(value);
  if (!filling.amountMints.has(name)) return shownText(value, filling);

  const token = mintToken(filling.amountMints.get(name), filling);
  return token === undefined ? `${value} base units` : decimal(value, token.decimals);
}

function showOutput(name: string, filling: Filling): string {
  const value = filling.values.outputs[name];

  return value === undefined
    ? `the ${name.replace(/([A-Z])/g, " $1").toLowerCase()}`
    : nameOf(value, filling.wallet);
}

/// "{inputs.amount} of {inputs.mint}" reads as "0.5 SOL" when the page knows the mint.
function render(template: string, filling: Filling): string {
  const amountsNamed = template.replace(AMOUNT_OF_MINT, (whole, amount: string, mint: string) => {
    const token = filling.amountMints.get(amount) === mint ? mintToken(mint, filling) : undefined;
    const value = filling.values.inputs[amount];
    if (token === undefined || typeof value !== "string") return whole;

    return `${decimal(value, token.decimals)} ${token.symbol}`;
  });

  return amountsNamed.replace(REFERENCE, (_, kind: string, name: string) =>
    kind === "outputs" ? showOutput(name, filling) : show(name, filling)
  );
}

export async function guaranteesOf(
  intent: IntentRequest,
  outputs: Record<string, string>,
  wallet: Naming
): Promise<string[]> {
  const recipe = await versionOf(intent.implementation ?? "");
  const [definition, implementation] = await Promise.all([
    interfaceOf(intent.interface),
    once(implementations, `${recipe.id}@${recipe.version}`, () =>
      serviceCall(() => service.implementationVersion(recipe.id, recipe.version)).then(
        (published) => published.document
      )
    ),
  ]);
  const conditions = [...definition.postConditions, ...(implementation.postConditions ?? [])];

  return renderConditions(definition, conditions, { inputs: intent.inputs, outputs }, wallet);
}

/// The interface's display, filled with the intent's inputs, such as "Send 1 SOL to bob".
export async function displayOf(
  intent: Pick<IntentRequest, "interface" | "inputs">,
  wallet: Naming
): Promise<string> {
  const definition = await interfaceOf(intent.interface);
  const values = { inputs: intent.inputs, outputs: {} };
  const [display = ""] = renderConditions(
    definition,
    [{ message: definition.display }],
    values,
    wallet
  );

  return display;
}

async function interfaceOf(reference: string): Promise<InterfaceDefinition> {
  const face = await versionOf(reference);

  return once(interfaces, `${face.id}@${face.version}`, () =>
    serviceCall(() => service.interfaceVersion(face.id, face.version)).then(
      (published) => published.document
    )
  );
}

/// Each condition's template, filled with `values`. An amount shows with its mint's decimals.
export function renderConditions(
  definition: InterfaceDefinition,
  conditions: readonly { message: string }[],
  values: KnownValues,
  wallet: Naming
): string[] {
  const amountMints = new Map(
    definition.inputs.flatMap((input) => {
      const mint = input.display?.amount?.mint;
      return mint === undefined ? [] : [[input.name, mint] as const];
    })
  );
  const filling = { values, amountMints, wallet };

  return conditions.map((condition) => render(condition.message, filling));
}
