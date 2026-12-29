// The values that a text input of a registry label kind takes, from the registry's catalog: the
// publishers, the actions and the providers, each as the published scope actions read it. Two
// groups stand for several actions of a list: the sends, which pay out (`payouts.ts`), and the
// scope changes, which change the bunker's own scope.

import type { NamedValue } from "@intents/command/model/named-values";

import { payoutOf } from "@/model/payouts";
import { type Catalog, type CatalogAction, familiesText } from "@/model/publisher-catalog";

export const PUBLISHER_KIND = "registry.organization";
export const ACTION_KIND = "registry.interface";
export const PROVIDER_KIND = "registry.implementation";

/// The themes of the actions that change a bunker's scope: the registry's rules and the scope guard.
export const SCOPE_THEMES: readonly string[] = ["scope", "guard"];

const nameOf = (id: string) => id.split("/")[1] ?? id;

export const themeOf = (id: string): string => nameOf(id).split(".")[0] ?? "";

/// `solana.org/token.transfer@^1`, as a scope action takes an action.
export const actionValue = (action: CatalogAction): string => `${action.id}@^${action.major}`;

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

/// The word that a command types for each action, such as `token.transfer`.
export const actionNames = (catalog: Catalog): Map<CatalogAction, string> =>
  uniqueNames(catalog.actions, (action) => action.id);

function group(name: string, actions: readonly CatalogAction[], detail: string): NamedValue[] {
  return actions.length === 0
    ? []
    : [{ name, value: actions.map(actionValue).join(","), detail: `${detail}: ${actions.length}` }];
}

function actionValues(catalog: Catalog): NamedValue[] {
  const names = actionNames(catalog);
  const sends = catalog.actions.filter((action) => payoutOf(action.definition) !== null);
  const scopeChanges = catalog.actions.filter((action) =>
    SCOPE_THEMES.includes(themeOf(action.id))
  );

  return [
    ...group("sends", sends, "every action that pays out"),
    ...group("scope changes", scopeChanges, "every action that changes a scope"),
    ...catalog.actions.map((action) => ({
      name: names.get(action) ?? action.id,
      label: action.title,
      value: actionValue(action),
      detail: `${action.publisher} · ${action.family}`,
    })),
  ];
}

export function registryValues(catalog: Catalog): Map<string, readonly NamedValue[]> {
  const providers = catalog.actions.flatMap((action) =>
    action.providers.map((provider) => ({ action, provider }))
  );
  const providerNames = uniqueNames(providers, ({ provider }) => provider.candidate.id);

  return new Map<string, readonly NamedValue[]>([
    [
      PUBLISHER_KIND,
      catalog.publishers.map((publisher) => ({
        name: publisher.name,
        value: publisher.name,
        detail: familiesText(publisher.providers, catalog.actions) || "no actions yet",
      })),
    ],
    [ACTION_KIND, actionValues(catalog)],
    [
      PROVIDER_KIND,
      providers.map((entry) => ({
        name: providerNames.get(entry) ?? entry.provider.candidate.id,
        label: `${entry.action.title}, with ${entry.provider.name}`,
        value: `${entry.provider.candidate.id}@${entry.provider.candidate.version}`,
        detail: `${entry.provider.publisher} · version ${entry.provider.candidate.version}`,
      })),
    ],
  ]);
}
