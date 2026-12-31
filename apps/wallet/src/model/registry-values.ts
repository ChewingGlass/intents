// The values that a text input of a registry label kind takes, from the registry's catalog: the
// publishers, the actions and the providers, each as the published scope actions read it. A send
// that a restriction limits goes with the inputs that the restriction names, from its payout
// (`payouts.ts`): its recipient, or its amount and its mint. Groups stand for several actions of a
// list: the sends, which pay out, and the scope changes, which change the bunker's own scope.

import type { NamedValue } from "@intents/command/model/named-values";

import { type Payout, payoutOf } from "@/model/payouts";
import { type Catalog, type CatalogAction, familiesText } from "@/model/publisher-catalog";

export const PUBLISHER_KIND = "registry.organization";
export const ACTION_KIND = "registry.interface";
export const PROVIDER_KIND = "registry.implementation";
/// The name of an interface of the organization that the command names, such as `labels.add`.
export const INTERFACE_NAME_KIND = "registry.interface.name";
/// A published major of the interface that the command names.
export const INTERFACE_MAJOR_KIND = "registry.interface.major";
/// A send with the input that names its recipient, such as `solana.org/token.transfer@^1 to`.
export const RECIPIENT_KIND = "registry.payout.recipient";
/// A send with the inputs of its amount and its mint, such as `… amount mint`.
export const AMOUNT_KIND = "registry.payout.amount";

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

/// The sends, each with the words that `wordsOf` gives it, and the group of all of them.
function payoutValues(
  catalog: Catalog,
  wordsOf: (payout: Payout) => string[] | null,
  detail: string
): NamedValue[] {
  const names = actionNames(catalog);
  const sends = catalog.actions.flatMap((action) => {
    const payout = payoutOf(action.definition);
    const words = payout === null ? null : wordsOf(payout);
    return words === null ? [] : [{ action, value: [actionValue(action), ...words].join(" ") }];
  });

  return [
    ...(sends.length === 0
      ? []
      : [{ name: "sends", value: sends.map(({ value }) => value).join(","), detail }]),
    ...sends.map(({ action, value }) => ({
      name: names.get(action) ?? action.id,
      label: action.title,
      value,
      detail: `${action.publisher} · ${action.family}`,
    })),
  ];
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

/// Each action's name under its publisher, by its title.
const interfaceNameValues = (catalog: Catalog): NamedValue[] =>
  catalog.actions.map((action) => ({
    name: nameOf(action.id),
    label: action.title,
    value: nameOf(action.id),
    detail: `${action.publisher} · ${action.family}`,
    requires: [{ kind: PUBLISHER_KIND, value: action.publisher }],
  }));

/// Each published major of each action, the head's first.
const interfaceMajorValues = (catalog: Catalog): NamedValue[] =>
  catalog.actions.flatMap((action) =>
    action.majors.map((major) => ({
      name: String(major),
      value: String(major),
      detail: major === action.major ? `the major of ${action.title}` : "an older major",
      requires: [
        { kind: PUBLISHER_KIND, value: action.publisher },
        { kind: INTERFACE_NAME_KIND, value: nameOf(action.id) },
      ],
    }))
  );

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
    [INTERFACE_NAME_KIND, interfaceNameValues(catalog)],
    [INTERFACE_MAJOR_KIND, interfaceMajorValues(catalog)],
    [
      RECIPIENT_KIND,
      payoutValues(
        catalog,
        (payout) => payout.recipients.slice(0, 1),
        "every action that pays out"
      ),
    ],
    [
      AMOUNT_KIND,
      payoutValues(
        catalog,
        (payout) => (payout.amount === null ? null : [payout.amount, payout.mint]),
        "every action that pays out a stated amount"
      ),
    ],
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
