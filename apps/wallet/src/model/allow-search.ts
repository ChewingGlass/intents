// The search of "Allow more": publishers, actions and providers whose names hold the typed words,
// each with the rule that allows it and the sentence that explains the difference.

import type { Catalog } from "@/model/publisher-catalog";
import { rulesPermit } from "@/model/scope-rule";

export interface AllowOption {
  kind: "publisher" | "action" | "provider";
  rule: string;
  title: string;
  /// What the option allows, as the difference between the kinds.
  explanation: string;
  id: string;
  /// The scope allows it already.
  allowed: boolean;
}

const MAX_EACH = 6;

const matches = (query: string, ...texts: string[]) => {
  const words = query
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word !== "");

  return (
    words.length > 0 &&
    words.every((word) => texts.some((text) => text.toLowerCase().includes(word)))
  );
};

/// The options that `query` finds, publishers first, at most six of each kind. `rules` marks the
/// options that the scope allows already.
export function allowOptions(
  catalog: Catalog,
  rules: readonly string[],
  query: string
): AllowOption[] {
  const publishers = catalog.publishers
    .filter((publisher) => matches(query, publisher.name, publisher.profile?.displayName ?? ""))
    .slice(0, MAX_EACH)
    .map(
      (publisher): AllowOption => ({
        kind: "publisher",
        rule: `org:${publisher.name}`,
        title: publisher.profile?.displayName ?? publisher.name,
        explanation: `Everything ${publisher.name} publishes, now or later.`,
        id: publisher.name,
        allowed: rules.includes(`org:${publisher.name}`),
      })
    );
  const actions = catalog.actions
    .filter((action) => matches(query, action.title, action.id, action.family))
    .slice(0, MAX_EACH)
    .map(
      (action): AllowOption => ({
        kind: "action",
        rule: `interface:${action.id}@^${action.major}`,
        title: action.title,
        explanation: "This action, from any provider.",
        id: action.id,
        allowed: action.providers.every((provider) => rulesPermit(rules, provider.candidate)),
      })
    );
  const providers = catalog.actions
    .flatMap((action) => action.providers.map((provider) => ({ action, provider })))
    .filter(({ action, provider }) =>
      matches(query, provider.name, provider.candidate.id, action.title)
    )
    .slice(0, MAX_EACH)
    .map(
      ({ action, provider }): AllowOption => ({
        kind: "provider",
        rule: `impl:${provider.candidate.id}@${provider.candidate.version}`,
        title: `${action.title}, with ${provider.name}`,
        explanation: `This action with ${provider.name} only, version ${provider.candidate.version}.`,
        id: provider.candidate.id,
        allowed: rulesPermit(rules, provider.candidate),
      })
    );

  return [...publishers, ...actions, ...providers];
}
