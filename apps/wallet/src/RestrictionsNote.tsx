// The restrictions that a publisher's providers state, as descriptions of its list row.

import { Collapsible } from "@solana/ui/collapsible";
import { List } from "@solana/ui/list";

import type { CatalogProvider } from "@/model/publisher-catalog";
import { restrictionsSummary } from "@/model/restrictions-summary";

export function RestrictionsNote(props: { providers: readonly CatalogProvider[] }) {
  const lines = restrictionsSummary(props.providers) ?? [];

  return lines.map((line) =>
    line.countedCountries.length === 0 ? (
      <List.Description key={line.text}>{line.text}</List.Description>
    ) : (
      <Collapsible.Root key={line.text}>
        <List.Description>{line.text}</List.Description>
        <Collapsible.Trigger className="type-body-xs">Which countries</Collapsible.Trigger>
        <Collapsible.Panel>
          <p className="type-body-xs text-subtle wrap-anywhere">
            {line.countedCountries.join(", ")}.
          </p>
        </Collapsible.Panel>
      </Collapsible.Root>
    )
  );
}
