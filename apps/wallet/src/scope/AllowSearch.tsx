// "Allow more": a search over the published publishers, actions and providers by their names. A
// result opens the confirmation of the rule that allows it.

import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useState } from "react";

import { type AllowOption, allowOptions } from "@/model/allow-search";
import type { ScopeRules } from "@/model/scope-rule";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { useScopePage } from "./scope-page-context";

const GROUPS: readonly { kind: AllowOption["kind"]; label: string }[] = [
  { kind: "publisher", label: "Publishers" },
  { kind: "action", label: "Actions, from any provider" },
  { kind: "provider", label: "Actions with one provider" },
];

const allowing = (option: AllowOption): ProposedChange => ({
  title: `Allow: ${option.title}`,
  edits: [{ kind: "widen", add: [option.rule] }],
  effect: [
    option.explanation,
    "Allow only what you trust. You still review and sign every action.",
  ],
});

export function AllowSearch(props: { scope: ScopeRules }) {
  const page = useScopePage();
  const [query, setQuery] = useState("");
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const options = page.catalog === undefined ? [] : allowOptions(page.catalog, props.scope, query);
  const refused = page.own.lock !== "editable";

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <Field.Root>
        <Field.Label>Allow more</Field.Label>
        <Input
          id="allow-search"
          value={query}
          disabled={refused}
          placeholder="Search publishers and actions, such as swap or orca"
          onChange={(event) => setQuery(event.target.value)}
        />
        {refused && (
          <Field.Description>This bunker's scope can only allow less now.</Field.Description>
        )}
      </Field.Root>
      {query.trim() !== "" && options.length === 0 && (
        <p className="type-body-xs text-subtle">
          Nothing published matches this. Try a publisher's name, or write a rule in Advanced.
        </p>
      )}
      {GROUPS.map(({ kind, label }) => {
        const shown = options.filter((option) => option.kind === kind);

        return shown.length === 0 ? null : (
          <List.Root key={kind} aria-label={label}>
            {shown.map((option) => (
              <List.Item key={option.rule} className="flex-wrap">
                <List.Content className="min-w-0">
                  <List.Title className="wrap-anywhere">{option.title}</List.Title>
                  <List.Description className="wrap-anywhere">
                    {option.explanation} <span className="text-subtle">{option.id}</span>
                  </List.Description>
                </List.Content>
                <List.End>
                  <Button
                    size="xs"
                    variant="secondary"
                    disabled={option.allowed}
                    aria-label={`Allow ${option.title}`}
                    onClick={() => setProposed(allowing(option))}
                  >
                    {option.allowed ? "Allowed" : "Allow…"}
                  </Button>
                </List.End>
              </List.Item>
            ))}
          </List.Root>
        );
      })}
      {proposed !== null && (
        <ChangeConfirm
          change={proposed}
          scope={page.own}
          onLanded={page.onLanded}
          onClose={() => {
            setProposed(null);
            setQuery("");
          }}
        />
      )}
    </div>
  );
}
