// "What this bunker can do": one row for each entry of the governing scope, in the words of the
// stories, with Remove on each row, the search that allows more, and the advanced rule.

import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useState } from "react";

import { type AllowedRow, allowedRows } from "@/model/allowed-rows";
import { limitsSentence } from "@/model/limit-words";
import { scopeRulesOf } from "@/model/scope-rule";
import { NamedText } from "@/NamedText";
import { namedParts } from "@/names";
import { AdvancedRule } from "./AdvancedRule";
import { AllowSearch } from "./AllowSearch";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

function removal(row: AllowedRow, count: number): ProposedChange {
  return {
    title: `Remove: ${row.title}`,
    edits: [{ kind: "narrow", remove: [row.rule] }],
    effect: [
      "Your bunker stops taking these actions as soon as you sign.",
      ...(count > 1 ? [`This removes the ${count} rules for it, with each of their limits.`] : []),
    ],
  };
}

export function AllowedSection() {
  const page = useScopePage();
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const rules = page.governing.rules.map(({ rule }) => rule);
  const editable = page.readOnly === null && page.governing === page.own;
  const rows = page.catalog === undefined ? [] : allowedRows(rules, page.catalog);
  const keyOf = (rule: string, index: number) =>
    `${rule}#${rules.slice(0, index).filter((one) => one === rule).length}`;
  const count = (rule: string) => rules.filter((one) => one === rule).length;

  return (
    <Section
      title="What this bunker can do"
      state={
        rules.length === 0
          ? "This bunker can do nothing. Allow a publisher or an action below."
          : `This bunker can take the actions of ${rules.length === 1 ? "1 rule" : `${rules.length} rules`}.`
      }
    >
      {rows.length > 0 && (
        <List.Root aria-label="Allowed">
          {rows.map((row, index) => (
            <List.Item key={keyOf(row.rule, index)} className="flex-wrap">
              <List.Content className="min-w-0">
                <List.Title className="wrap-anywhere">{row.title}</List.Title>
                <List.Description className="wrap-anywhere">{row.detail}</List.Description>
                {row.kind !== "unknown" && (
                  <List.Description className="wrap-anywhere type-body-xs">
                    {row.rule}
                  </List.Description>
                )}
                <RowLimits index={index} />
              </List.Content>
              {editable && (
                <List.End>
                  <Button
                    size="xs"
                    variant="secondary"
                    aria-label={`Remove ${row.title}`}
                    onClick={() => setProposed(removal(row, count(row.rule)))}
                  >
                    Remove
                  </Button>
                </List.End>
              )}
            </List.Item>
          ))}
        </List.Root>
      )}
      {proposed !== null && (
        <ChangeConfirm
          change={proposed}
          scope={page.own}
          onLanded={page.onLanded}
          onClose={() => setProposed(null)}
        />
      )}
      {editable && <AllowSearch scope={scopeRulesOf(page.governing)} />}
      {editable && <AdvancedRule />}
    </Section>
  );
}

function RowLimits(props: { index: number }) {
  const { held, wallet } = useScopePage();
  const limits = held?.allows[props.index]?.limits ?? [];
  if (limits.length === 0) return null;

  return (
    <List.Description className="wrap-anywhere text-strong">
      <NamedText parts={namedParts(limitsSentence(limits), wallet, wallet.holdings)} copy={false} />
    </List.Description>
  );
}
