// An action built from an interface's inputs, for an interface that the registry offers and no
// curated action covers. The page fills what it knows: the vault, a new account's key, and in a
// multisig the multisig and its next index. The person types the rest and reads the text that the
// registry renders before signing.

import { amountMintOf, type InterfaceDefinition } from "@sdp/intents-client/service";

export type ScopeKind = "wallet" | "multisig";

/// What the registry offers: interface and implementation ids without versions, the definition of
/// each interface the page acts on, and the generic actions for the interfaces that no curated
/// action covers.
export interface Offered {
  interfaces: ReadonlySet<string>;
  implementations: ReadonlySet<string>;
  definitions: ReadonlyMap<string, InterfaceDefinition>;
  generic: GenericAction[];
  /** Every organization that the registry lists, for the person to pick from. */
  organizations: string[];
}

/// An input that the page fills.
export type AutoFill = "vault" | "newKey" | "multisig" | "nextIndex";

export interface AutoInput {
  name: string;
  fill: AutoFill;
}

export type FieldKind = "address" | "amount" | "integer" | "text" | "flag" | "addresses" | "texts";

/// An input that the person types. An amount's decimals come from the mint that `mintInput` names.
export interface GenericField {
  name: string;
  label: string;
  kind: FieldKind;
  /** The input's base type, such as `u16`, which sets how an integer is sent. */
  type: string;
  optional: boolean;
  mintInput: string | null;
}

export interface GenericAction {
  id: "generic";
  title: string;
  /** The interface's display, with each value as "…". */
  description: string;
  interface: string;
  implementation: null;
  slots: ["values"];
  scope: ScopeKind;
  display: string;
  auto: AutoInput[];
  fields: GenericField[];
}

const INTEGER = /^[ui](8|16|32|64|128)$/;
/// A value in a display or a condition, such as `{inputs.amount}`.
export const REFERENCE = /\{(inputs|outputs)\.(\w+)\}/g;
const MINT_REFERENCE = /^\{inputs\.(\w+)\}$/;

export type Input = InterfaceDefinition["inputs"][number];

/// "proposeRemoveMember" as "propose remove member".
export function words(name: string): string {
  return name.replace(/([A-Z])/g, " $1").toLowerCase();
}

export function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function fieldKind(input: Input): FieldKind | null {
  if (typeof input.type !== "string") {
    if (input.type.array === "address" || input.type.array === "mint") return "addresses";
    return input.type.array === "string" ? "texts" : null;
  }

  if (input.type === "address" || input.type === "mint") return "address";
  if (input.type === "string") return "text";
  if (input.type === "bool") return "flag";
  if (!INTEGER.test(input.type)) return null;

  return amountMintOf(input.display?.amount) === null ? "integer" : "amount";
}

/// What the page fills for `input` of `definition`, or `null` when the person types it.
export function pageFillOf(input: Input, definition: InterfaceDefinition): AutoFill | null {
  const parts = (definition.id.split("/")[1] ?? "").split(".");
  const proposes = parts[0] === "multisig" && (parts.at(-1) ?? "").startsWith("propose");
  const signers = definition.inputs.filter((candidate) => candidate.signer === true);
  return autoFill(input, signers, proposes);
}

/// What the page sends for an input that the person may set but leaves out: a fixed value, or a
/// value the page fills. An optional input with no default is left empty.
export type PageDefault = { value: string } | { fill: AutoFill };

const PAGE_DEFAULTS: Partial<Record<string, PageDefault>> = {
  decimals: { value: "6" },
  mintAuthority: { fill: "vault" },
};

export function pageDefaultOf(input: Input): PageDefault | null {
  return PAGE_DEFAULTS[input.name] ?? null;
}

function autoFill(input: Input, signers: Input[], proposes: boolean): AutoFill | null {
  if (input.signer === true) return signers.indexOf(input) === 0 ? "vault" : "newKey";
  if (input.name === "multisig" && input.type === "address") return "multisig";
  if (input.name === "transactionIndex" && proposes) return "nextIndex";

  return null;
}

/// The form for an interface, or `null` when the page cannot fill one of its inputs: bytes, an
/// intent, or a transaction index of a stored proposal, which a vote names and a form cannot pick.
export function genericAction(definition: InterfaceDefinition): GenericAction | null {
  const [, name = ""] = definition.id.split("/");
  const parts = name.split(".");
  const verb = parts.at(-1) ?? name;
  const proposes = parts[0] === "multisig" && verb.startsWith("propose");
  const signers = definition.inputs.filter((input) => input.signer === true);
  const auto: AutoInput[] = [];
  const fields: GenericField[] = [];

  for (const input of definition.inputs) {
    const fill = autoFill(input, signers, proposes);
    if (fill !== null) {
      auto.push({ name: input.name, fill });
      continue;
    }

    const kind = fieldKind(input);
    if (kind === null || input.name === "transactionIndex") return null;

    const mint = MINT_REFERENCE.exec(amountMintOf(input.display?.amount) ?? "")?.[1] ?? null;
    fields.push({
      name: input.name,
      label: capitalized(words(input.name)),
      kind: kind === "amount" && mint === null ? "integer" : kind,
      type: typeof input.type === "string" ? input.type : input.type.array,
      optional: input.optional === true,
      mintInput: mint,
    });
  }

  if (!auto.some((entry) => entry.fill === "vault")) return null;

  const major = definition.version.split(".")[0] ?? "1";
  return {
    id: "generic",
    title: `${capitalized(words(verb))} (${parts.slice(0, -1).join(".") || name})`,
    description: definition.display.replace(REFERENCE, "…"),
    interface: `${definition.id}@^${major}`,
    implementation: null,
    slots: ["values"],
    scope: auto.some((entry) => entry.fill === "multisig") ? "multisig" : "wallet",
    display: definition.display,
    auto,
    fields,
  };
}
