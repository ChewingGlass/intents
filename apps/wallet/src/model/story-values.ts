// The values that the story box offers for its blanks, from the registry's catalog: publishers,
// actions and providers. Each value is the rule that it stands for.

import type { NamedValue } from "@intents/command/model/named-values";

import { type Catalog, familiesText } from "@/model/publisher-catalog";
import { ACTION_KIND, PROVIDER_KIND, PUBLISHER_KIND } from "@/model/story-definitions";

const nameOf = (id: string) => id.split("/")[1] ?? id;

/// One word for each value. A name that two publishers share takes its publisher.
function uniqueNames<T>(items: readonly T[], idOf: (item: T) => string): Map<T, string> {
  const counts = new Map<string, number>();
  for (const item of items)
    counts.set(nameOf(idOf(item)), (counts.get(nameOf(idOf(item))) ?? 0) + 1);

  return new Map(
    items.map((item) => {
      const id = idOf(item);

      return [item, (counts.get(nameOf(id)) ?? 0) > 1 ? id : nameOf(id)];
    })
  );
}

export function storyValues(catalog: Catalog): Map<string, readonly NamedValue[]> {
  const actionNames = uniqueNames(catalog.actions, (action) => action.id);
  const providers = catalog.actions.flatMap((action) =>
    action.providers.map((provider) => ({ action, provider }))
  );
  const providerNames = uniqueNames(providers, ({ provider }) => provider.candidate.id);

  return new Map<string, readonly NamedValue[]>([
    [
      PUBLISHER_KIND,
      catalog.publishers.map((publisher) => ({
        name: publisher.name,
        value: `org:${publisher.name}`,
        detail: familiesText(publisher.providers, catalog.actions) || "no actions yet",
      })),
    ],
    [
      ACTION_KIND,
      catalog.actions.map((action) => ({
        name: actionNames.get(action) ?? action.id,
        label: action.title,
        value: `interface:${action.id}@^${action.major}`,
        detail: `${action.publisher} · ${action.family}`,
      })),
    ],
    [
      PROVIDER_KIND,
      providers.map((entry) => ({
        name: providerNames.get(entry) ?? entry.provider.candidate.id,
        label: `${entry.action.title}, with ${entry.provider.name}`,
        value: `impl:${entry.provider.candidate.id}@${entry.provider.candidate.version}`,
        detail: `${entry.provider.publisher} · version ${entry.provider.candidate.version}`,
      })),
    ],
  ]);
}
