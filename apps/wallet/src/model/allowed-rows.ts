// What a scope allows, one row for each entry, in the words of the stories. The rows come from the
// stored entries and the catalog alone, so an entry reads the same whichever control wrote it.

import type { Catalog, CatalogAction, CatalogProvider } from "@/model/publisher-catalog";
import { type ParsedRule, parseRule } from "@/model/scope-rule";

export type AllowedRow =
  | { kind: "publisher"; rule: string; publisher: string; title: string; detail: string }
  | { kind: "action"; rule: string; action: CatalogAction; title: string; detail: string }
  | { kind: "provider"; rule: string; provider: CatalogProvider; title: string; detail: string }
  | { kind: "unknown"; rule: string; title: string; detail: string };

const actionsText = (count: number) => (count === 1 ? "1 action" : `${count} actions`);

function publisherRow(rule: string, name: string, catalog: Catalog): AllowedRow {
  const publisher = catalog.publishers.find((one) => one.name === name);
  const count = publisher?.providers.length ?? 0;

  return {
    kind: "publisher",
    rule,
    publisher: name,
    title: `Everything from ${name}`,
    detail:
      publisher === undefined
        ? `The registry lists no publisher ${name} yet. Anything that it publishes later is allowed.`
        : `${actionsText(count)} today, and any that ${name} adds later.`,
  };
}

const unknownRow = (rule: string): AllowedRow => ({
  kind: "unknown",
  rule,
  title: rule,
  detail: "The registry lists nothing that this rule names.",
});

function rowOf(rule: string, parsed: ParsedRule, catalog: Catalog): AllowedRow {
  switch (parsed.kind) {
    case "org":
      return publisherRow(rule, parsed.organization, catalog);
    case "interface": {
      const action = catalog.actions.find(
        (one) => one.id === parsed.id && one.major === parsed.major
      );
      if (action === undefined) return unknownRow(rule);

      return {
        kind: "action",
        rule,
        action,
        title: `${action.title}, from any provider`,
        detail: `Published by ${action.publisher}. Any provider that it approves, now or later.`,
      };
    }
    case "impl": {
      const provider = catalog.actions
        .flatMap((action) => action.providers.map((one) => ({ action, provider: one })))
        .find(({ provider: one }) => one.candidate.id === parsed.id);
      if (provider === undefined) return unknownRow(rule);

      return {
        kind: "provider",
        rule,
        provider: provider.provider,
        title: `${provider.action.title}, with ${provider.provider.name} only`,
        detail: `Version ${parsed.version} only. A newer version needs a new allow.`,
      };
    }
    default:
      return parsed satisfies never;
  }
}

/// One row for each rule, in the order of the scope.
export function allowedRows(rules: readonly string[], catalog: Catalog): AllowedRow[] {
  return rules.map((rule) => {
    const parsed = parseRule(rule);

    return parsed === null ? unknownRow(rule) : rowOf(rule, parsed, catalog);
  });
}
