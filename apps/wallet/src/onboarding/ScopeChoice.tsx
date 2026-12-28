import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { Radio } from "@solana/ui/radio";
import { RadioGroup } from "@solana/ui/radio-group";
import { useState } from "react";

import type { NewWalletScope } from "@/devnet/scope-choice";
import { DEFAULT_ENTRIES, entryRefusal } from "@/devnet/scope-entries";
import { Warning } from "@/ScopeSettings";

type Kind = NewWalletScope["kind"];

const KINDS: readonly { kind: Kind; label: string }[] = [
  { kind: "default", label: "Default" },
  { kind: "custom", label: "Custom entries" },
  { kind: "existing", label: "Existing scope" },
];

const DESCRIPTION: Record<Kind, string> = {
  default: "Your bunker can use actions from solana.org and chewing.glass.",
  custom: "Start from the defaults, then add or remove entries.",
  existing: "Your bunker follows a scope that someone else controls. Paste its address.",
};

function startOf(kind: Kind): NewWalletScope {
  switch (kind) {
    case "default":
      return { kind };
    case "custom":
      return { kind, entries: DEFAULT_ENTRIES };
    case "existing":
      return { kind, address: "" };
    default:
      return kind satisfies never;
  }
}

/// Whether `choice` holds what the choice needs before the bunker opens.
export function isComplete(choice: NewWalletScope): boolean {
  switch (choice.kind) {
    case "default":
      return true;
    case "custom":
      return entryRefusal(choice.entries) === null;
    case "existing":
      return choice.address.trim() !== "";
    default:
      return choice satisfies never;
  }
}

/// Picks the scope of a new bunker. A custom list shows the refusal inline.
export function ScopeChoice(props: {
  value: NewWalletScope;
  disabled: boolean;
  onChange: (choice: NewWalletScope) => void;
}) {
  const { value } = props;

  return (
    <Field.Root>
      <div id="scope-choice-label" className="type-label-md-strong text-strong">
        Scope
      </div>
      <RadioGroup
        value={value.kind}
        disabled={props.disabled}
        aria-labelledby="scope-choice-label"
        onValueChange={(next) => {
          const picked = KINDS.find(({ kind }) => kind === next);
          if (picked !== undefined) props.onChange(startOf(picked.kind));
        }}
      >
        {KINDS.map(({ kind, label }) => (
          <Field.Item key={kind}>
            <Radio.Root value={kind}>
              <Radio.Indicator />
            </Radio.Root>
            <Field.Label>
              <span className="cap-trim">{label}</span>
            </Field.Label>
          </Field.Item>
        ))}
      </RadioGroup>
      <Field.Description>{DESCRIPTION[value.kind]}</Field.Description>
      {value.kind === "custom" && (
        <CustomEntries
          entries={value.entries}
          disabled={props.disabled}
          onChange={(entries) => props.onChange({ kind: "custom", entries })}
        />
      )}
      {value.kind === "existing" && (
        <Input
          id="existing-scope"
          aria-label="Scope address"
          value={value.address}
          disabled={props.disabled}
          placeholder="Scope address"
          onChange={(e) => props.onChange({ kind: "existing", address: e.target.value })}
        />
      )}
      {value.kind === "existing" && (
        <Warning>
          Whoever controls this scope can change it unless it is frozen. A change can block every
          action of your bunker, withdrawals included, and leave you no way to move funds out.
        </Warning>
      )}
    </Field.Root>
  );
}

function CustomEntries(props: {
  entries: readonly string[];
  disabled: boolean;
  onChange: (entries: readonly string[]) => void;
}) {
  const [text, setText] = useState("");
  const refusal = entryRefusal(props.entries);
  const added = text.trim();

  return (
    <div className="flex flex-col gap-2xs">
      <List.Root aria-label="Scope entries">
        {props.entries.map((entry) => (
          <List.Item key={entry}>
            <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">{entry}</span>
            <Button
              size="xs"
              variant="ghost"
              aria-label={`Remove ${entry}`}
              disabled={props.disabled}
              onClick={() => props.onChange(props.entries.filter((other) => other !== entry))}
            >
              Remove
            </Button>
          </List.Item>
        ))}
      </List.Root>
      <div className="flex gap-2xs">
        <Input
          id="custom-entry"
          aria-label="Entry to add"
          className="min-w-0 flex-1"
          value={text}
          disabled={props.disabled}
          placeholder="org:ore.com or interface:chewing.glass/token.transfer@^1"
          onChange={(e) => setText(e.target.value)}
        />
        <Button
          variant="secondary"
          disabled={added === "" || props.disabled || props.entries.includes(added)}
          onClick={() => {
            props.onChange([...props.entries, added]);
            setText("");
          }}
        >
          Add
        </Button>
      </div>
      {refusal !== null && (
        <p role="alert" className="type-body-xs text-danger">
          {refusal}
        </p>
      )}
    </div>
  );
}
