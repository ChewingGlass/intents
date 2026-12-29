// "What this bunker refuses": the restrictions of the governing scope in plain words, with Remove on
// each row. A removal lets the bunker do more, so it waits for the delay.

import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useState } from "react";

import { type RestrictionRow, restrictionRows } from "@/model/restriction-rows";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

const removal = (row: RestrictionRow, remove: readonly string[]): ProposedChange => ({
  title: `Remove: ${row.title}`,
  edits: [{ kind: "narrow", remove }],
  effect: [
    "Your bunker can then do more, so this change waits for your loosening delay before it applies.",
  ],
});

export function RestrictionsSection() {
  const page = useScopePage();
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  if (page.catalog === undefined || page.held === undefined) return null;
  if (page.held.restrictions.length === 0) return null;

  const rows = restrictionRows(page.held.restrictions, page.catalog);
  const editable = page.readOnly === null && page.governing === page.own;

  return (
    <Section title="What this bunker refuses" state="These hold whichever rule allows the action.">
      <List.Root aria-label="Restrictions">
        {rows.map((row) => (
          <List.Item key={`${row.title}#${row.detail}`} className="flex-wrap">
            <List.Content className="min-w-0">
              <List.Title className="wrap-anywhere">{row.title}</List.Title>
              <List.Description className="wrap-anywhere">{row.detail}</List.Description>
            </List.Content>
            {editable && row.remove !== null && (
              <List.End>
                <Button
                  size="xs"
                  variant="secondary"
                  aria-label={`Remove ${row.title}`}
                  onClick={() => row.remove !== null && setProposed(removal(row, row.remove))}
                >
                  Remove
                </Button>
              </List.End>
            )}
          </List.Item>
        ))}
      </List.Root>
      {proposed !== null && (
        <ChangeConfirm
          change={proposed}
          scope={page.own}
          onLanded={page.onLanded}
          onClose={() => setProposed(null)}
        />
      )}
    </Section>
  );
}
