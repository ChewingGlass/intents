import { RiArrowDownLine } from "@remixicon/react";

import { Section } from "./Section";
import { Ticks } from "./Ticks";

const INPUTS = [
  ["owner", "address, signer"],
  ["vault", "address"],
  ["asset", "mint"],
  ["amount", "u64"],
  ["minShares", "u64"],
] as const;

const POSTCONDITIONS = [
  "outflow from owner of asset, at most amount",
  "inflow to owner of the share mint, at least minShares",
  "no other outflows from owner",
];

type Recipe = "builder program" | "static recipe" | "remote endpoint";

/// The approved implementations of `vault.deposit` today, with the recipe kind of each.
const IMPLEMENTATIONS: readonly { protocol: string; id: string; recipe: Recipe }[] = [
  { protocol: "Kamino", id: "kamino.vault.deposit", recipe: "builder program" },
  { protocol: "Jupiter Lend", id: "jupiter.lend.vault.deposit", recipe: "builder program" },
  { protocol: "Hastra", id: "hastra.prime.vault.deposit", recipe: "static recipe" },
  { protocol: "Ondo", id: "ondo.usdy.vault.deposit", recipe: "remote endpoint" },
];

const RECIPE_NOTE: Record<Recipe, string> = {
  "builder program": "The chain calls it by CPI and compares a hash.",
  "static recipe": "Accounts and data as registry data. Compared byte for byte.",
  "remote endpoint": "Offchain. Bound by its allowed programs and the postconditions.",
};

const ACCOUNTS = [
  ["InterfaceV1", "The interface document, for each version"],
  ["ImplementationV1", "The implementation document and its recipe, for each version"],
  ["VersionIndexV1", "The head, the versions, and the approved implementations"],
  ["LabelsV1", "An owner's address book, which the owner's messages print"],
] as const;

function InterfaceCard() {
  return (
    <div className="flex flex-col gap-md rounded-card border border-brand bg-brand-subtle p-lg">
      <p className="flex flex-wrap items-baseline gap-x-sm gap-y-2xs">
        <span className="type-label-md-strong text-brand">Interface</span>
        <code className="font-mono type-mono-md-strong text-strong">
          chewing.glass/vault.deposit
        </code>
      </p>
      <ul className="flex flex-wrap gap-xs" aria-label="Inputs">
        {INPUTS.map(([name, type]) => (
          <li key={name} className="rounded-item bg-page px-xs py-3xs font-mono type-mono-sm">
            <span className="text-strong">{name}</span> <span className="text-subtle">{type}</span>
          </li>
        ))}
      </ul>
      <ul className="flex flex-col gap-3xs type-body-sm text-strong" aria-label="Postconditions">
        {POSTCONDITIONS.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </div>
  );
}

function Implementations() {
  return (
    <ul className="grid grid-cols-2 gap-x-sm gap-y-lg lg:grid-cols-4 lg:gap-md">
      {IMPLEMENTATIONS.map((implementation) => (
        <li
          key={implementation.id}
          className="primer-plug flex flex-col gap-2xs rounded-card border border-default p-md"
        >
          <span className="type-body-md-strong text-strong">{implementation.protocol}</span>
          <code className="truncate font-mono type-mono-xs text-subtle">{implementation.id}</code>
          <span className="mt-xs type-label-sm-strong text-brand">{implementation.recipe}</span>
          <span className="type-body-xs text-subtle">{RECIPE_NOTE[implementation.recipe]}</span>
        </li>
      ))}
    </ul>
  );
}

function RegistryAccounts() {
  return (
    <div className="flex flex-col gap-sm rounded-card bg-emphasized p-lg">
      <p className="type-label-md-strong text-strong">Registry accounts</p>
      <dl className="grid grid-cols-1 gap-x-xl gap-y-xs sm:grid-cols-[auto_1fr]">
        {ACCOUNTS.map(([name, holds]) => (
          <div key={name} className="contents">
            <dt className="font-mono type-mono-sm-strong text-strong">{name}</dt>
            <dd className="mb-xs type-body-sm text-subtle sm:mb-0">{holds}</dd>
          </div>
        ))}
      </dl>
      <p className="type-body-sm text-subtle">
        <Ticks text="Wallets, agents and `begin_intent` read the same accounts. Anyone can publish. The interface's approve authority picks what wallets show." />
      </p>
    </div>
  );
}

const Down = () => <RiArrowDownLine className="mx-auto size-icon-lg text-muted" aria-hidden />;

export function Model() {
  return (
    <Section
      id="model"
      title="One interface, many implementations"
      lede="An interface is the plug shape: typed inputs and the postconditions that every implementation must meet. Each protocol publishes its own implementation."
    >
      <figure className="flex flex-col gap-md">
        <InterfaceCard />
        <Down />
        <Implementations />
        <Down />
        <RegistryAccounts />
      </figure>
    </Section>
  );
}
