// "Advanced: write a rule": the rule syntax for what the stories do not cover, with the published
// rules as suggestions and a check of the form before the confirmation.

import { Button } from "@solana/ui/button";
import { Collapsible } from "@solana/ui/collapsible";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useId, useState } from "react";

import type { Catalog } from "@/model/publisher-catalog";
import { parseRule, ruleOfEntry } from "@/model/scope-rule";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { useScopePage } from "./scope-page-context";

const MAX_SUGGESTIONS = 8;

/// Every rule that names something published.
function publishedRules(catalog: Catalog): string[] {
  return [
    ...catalog.publishers.map((publisher) => `org:${publisher.name}`),
    ...catalog.actions.map((action) => `interface:${action.id}@^${action.major}`),
    ...catalog.actions.flatMap((action) =>
      action.providers.map(
        (provider) => `impl:${provider.candidate.id}@${provider.candidate.version}`
      )
    ),
  ];
}

/// Why `entries` cannot be added, or `null`.
function entriesProblem(entries: readonly string[]): string | null {
  const malformed = entries.find((entry) => parseRule(ruleOfEntry(entry)) === null);

  return malformed === undefined
    ? null
    : `${ruleOfEntry(malformed)} is not a rule. A rule is org:<publisher>, interface:<publisher>/<action>@^<major> or impl:<publisher>/<provider>@<version>.`;
}

export function AdvancedRule() {
  const page = useScopePage();
  const [text, setText] = useState("");
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const entries = text
    .split(";")
    .map((entry) => entry.trim())
    .filter((entry) => entry !== "");
  const problem = entries.length === 0 ? null : entriesProblem(entries);
  const known = page.catalog === undefined ? [] : publishedRules(page.catalog);
  const unknown = entries.filter((entry) => !known.includes(ruleOfEntry(entry)));
  const typed = entries.at(-1) ?? "";
  const suggestions = known
    .filter((rule) => typed !== "" && rule.startsWith(typed) && rule !== typed)
    .slice(0, MAX_SUGGESTIONS);

  return (
    <Collapsible.Root>
      <Collapsible.Trigger>Advanced: write a rule</Collapsible.Trigger>
      <Collapsible.Panel>
        <div className="flex flex-col gap-xs pt-xs">
          <RuleField text={text} suggestions={suggestions} onText={setText} />
          {problem !== null && (
            <p role="alert" className="type-body-xs text-danger">
              {problem}
            </p>
          )}
          {problem === null && unknown.length > 0 && (
            <p className="type-body-xs text-subtle">
              The registry lists nothing that {unknown.map(ruleOfEntry).join(", ")} names yet.
            </p>
          )}
          <Button
            size="sm"
            className="self-start"
            disabled={entries.length === 0 || problem !== null}
            onClick={() =>
              setProposed({
                title: "Add these rules",
                edits: [{ kind: "widen", add: entries }],
                effect: ["Your bunker can then take what these rules allow."],
              })
            }
          >
            Review the rules
          </Button>
          {proposed !== null && (
            <ChangeConfirm
              change={proposed}
              scope={page.own}
              onLanded={page.onLanded}
              onClose={() => {
                setProposed(null);
                setText("");
              }}
            />
          )}
        </div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}

function RuleField(props: {
  text: string;
  suggestions: readonly string[];
  onText: (text: string) => void;
}) {
  const listId = useId();

  return (
    <Field.Root>
      <Field.Label>Rules to add</Field.Label>
      <Input
        id="advanced-rule"
        value={props.text}
        list={listId}
        placeholder="interface:chewing.glass/token.transfer@^1 where to in label book"
        onChange={(event) => props.onText(event.target.value)}
      />
      <datalist id={listId}>
        {props.suggestions.map((rule) => (
          <option key={rule} value={rule} />
        ))}
      </datalist>
      <Field.Description>
        Separate rules with ";". Add limits after " where ", joined with " and ", such as "to in
        label book" or "amount &lt;= 5 and mint == &lt;mint&gt;".
      </Field.Description>
    </Field.Root>
  );
}
