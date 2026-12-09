// One action for each offered interface that writes. A multisig's page offers the actions that name
// a multisig, and fills it. The wallet page offers the others.

import type { InterfaceDefinition } from "@sdp/intents-client/service";

import { type Phrase, phraseOf, type ScopeKind, scopeFills } from "./grammar";
import type { Offered, OfferedImplementation } from "./offered";

export interface Action {
  id: string;
  version: string;
  definition: InterfaceDefinition;
  phrase: Phrase;
}

type PhrasesByScope = Map<ScopeKind, Phrase | null>;

/// A phrase depends on the definition and on its implementations' own inputs, so each list of
/// implementations keeps its own phrases.
const phrases = new WeakMap<InterfaceDefinition, WeakMap<object, PhrasesByScope>>();
const NO_IMPLEMENTATIONS: readonly OfferedImplementation[] = [];

function cachedPhrase(definition: InterfaceDefinition, offered: Offered, scope: ScopeKind) {
  const implementations = offered.implementations.get(definition.id) ?? NO_IMPLEMENTATIONS;
  const byList = phrases.get(definition) ?? new WeakMap<object, PhrasesByScope>();
  phrases.set(definition, byList);
  const known = byList.get(implementations) ?? new Map<ScopeKind, Phrase | null>();
  byList.set(implementations, known);
  if (!known.has(scope))
    known.set(scope, phraseOf(definition, offered.definitions, scope, implementations));

  return known.get(scope) ?? null;
}

function belongsIn(definition: InterfaceDefinition, scope: ScopeKind): boolean {
  const named = definition.inputs.some((input) => scopeFills(input, "multisig"));
  return scope === "multisig" ? named : !named;
}

/// The actions of a scope. A nested command takes the wallet's actions.
export function actionsIn(offered: Offered, scope: ScopeKind): Action[] {
  return [...offered.definitions.values()].flatMap((definition) => {
    const phrase = cachedPhrase(definition, offered, scope);
    if (definition.read === true || phrase === null || !belongsIn(definition, scope)) return [];

    return [{ id: definition.id, version: definition.version, definition, phrase }];
  });
}

/// `chewing.glass/token.transfer@^1` for version `1.2.0`.
export function caretRange(id: string, version: string): string {
  return `${id}@^${version.split(".")[0] ?? "1"}`;
}

/// The name of an implementation without the words of its interface's name, such as "kamino lend"
/// for `kamino.lend.vault.deposit` of `vault.deposit`.
export function implementationName(implementation: string, interfaceId: string): string {
  const parts = (id: string) => (withoutOrganization(id).split("@")[0] ?? "").split(".");
  const own = new Set(parts(interfaceId));
  const left = parts(implementation).filter((part) => !own.has(part));

  return left.map((part) => part.replace(/([A-Z])/g, " $1").toLowerCase()).join(" ");
}

export function withoutOrganization(id: string): string {
  return id.split("/")[1] ?? id;
}
