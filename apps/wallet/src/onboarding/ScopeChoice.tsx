// What a new bunker can do from the start: the publishers that every new bunker allows, a checkbox
// for each other publisher with what it adds, and an advanced choice of custom rules or a scope that
// someone else controls. One signed message opens the bunker with what the person picked.

import { Button } from "@solana/ui/button";
import { Checkbox } from "@solana/ui/checkbox";
import { Collapsible } from "@solana/ui/collapsible";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { Radio } from "@solana/ui/radio";
import { RadioGroup } from "@solana/ui/radio-group";
import { useState } from "react";

import { useCatalog } from "@/devnet/catalog";
import type { NewWalletScope } from "@/devnet/scope-choice";
import { DEFAULT_ENTRIES, entryRefusal } from "@/devnet/scope-entries";
import { InfoHint } from "@/InfoHint";
import { type CatalogPublisher, familiesText } from "@/model/publisher-catalog";
import { RestrictionsNote } from "@/RestrictionsNote";
import { Warning } from "@/ScopeSettings";

const orgRule = (name: string) => `org:${name}`;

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

/// The publishers that the choice adds to the defaults, when it is a list of publishers.
function addedPublishers(choice: NewWalletScope, defaults: readonly string[]): string[] {
  if (choice.kind !== "custom") return [];

  return choice.entries
    .filter((entry) => !defaults.includes(entry) && entry.startsWith("org:"))
    .map((entry) => entry.slice("org:".length));
}

/// The defaults with `added` publishers, or the default choice when it adds none.
function withPublishers(added: readonly string[], defaults: readonly string[]): NewWalletScope {
  return added.length === 0
    ? { kind: "default" }
    : { kind: "custom", entries: [...defaults, ...added.map(orgRule)] };
}

export function ScopeChoice(props: {
  value: NewWalletScope;
  disabled: boolean;
  onChange: (choice: NewWalletScope) => void;
}) {
  const catalog = useCatalog();
  const publishers = catalog.data?.publishers ?? [];
  const defaults = catalog.data?.defaults ?? DEFAULT_ENTRIES;
  const included = publishers.filter((one) => defaults.includes(orgRule(one.name)));
  const others = publishers.filter((one) => !defaults.includes(orgRule(one.name)));
  const added = addedPublishers(props.value, defaults);
  const [kind, setKind] = useState<AdvancedKind>(
    props.value.kind === "existing" ? "existing" : "publishers"
  );

  return (
    <Field.Root>
      <div className="flex items-center gap-xs">
        <div id="scope-choice-label" className="type-label-md-strong text-strong">
          Choose what your bunker can do
        </div>
        <InfoHint label="About: Choose what your bunker can do">
          Publishers write the actions that a bunker can take. You can change this later on the
          Scope page.
        </InfoHint>
      </div>
      <FromTheStart
        included={included}
        defaults={defaults}
        loading={catalog.isPending}
        failed={catalog.isError}
      />
      {others.length > 0 && (
        <List.Root aria-label="Other publishers">
          {others.map((publisher) => (
            <PublisherCheckbox
              key={publisher.name}
              publisher={publisher}
              checked={added.includes(publisher.name)}
              disabled={props.disabled || kind !== "publishers"}
              onChecked={(checked) =>
                props.onChange(
                  withPublishers(
                    checked
                      ? [...added, publisher.name]
                      : added.filter((one) => one !== publisher.name),
                    defaults
                  )
                )
              }
            />
          ))}
        </List.Root>
      )}
      <AdvancedChoice
        value={props.value}
        kind={kind}
        defaults={defaults}
        disabled={props.disabled}
        onKind={setKind}
        onChange={props.onChange}
      />
    </Field.Root>
  );
}

function FromTheStart(props: {
  included: readonly CatalogPublisher[];
  defaults: readonly string[];
  loading: boolean;
  failed: boolean;
}) {
  const { data } = useCatalog();
  if (props.loading) return <p className="type-body-sm text-subtle">Reading the publishers…</p>;

  if (props.failed || props.included.length === 0)
    return (
      <p className="type-body-sm text-subtle">
        Your bunker starts with{" "}
        {props.defaults.map((entry) => entry.replace("org:", "")).join(" and ")}.
      </p>
    );

  return (
    <p className="type-body-sm">
      From the start, your bunker can use{" "}
      {props.included
        .map(
          (publisher) =>
            `${publisher.name} (${familiesText(publisher.providers, data?.actions ?? []) || "its actions"})`
        )
        .join(" and ")}
      .
    </p>
  );
}

function PublisherCheckbox(props: {
  publisher: CatalogPublisher;
  checked: boolean;
  disabled: boolean;
  onChecked: (checked: boolean) => void;
}) {
  const { publisher } = props;
  const { data } = useCatalog();

  return (
    <List.Item>
      <List.Media>
        <Checkbox.Root
          aria-label={`Also allow ${publisher.name}`}
          checked={props.checked}
          disabled={props.disabled}
          onCheckedChange={props.onChecked}
        >
          <Checkbox.Indicator />
        </Checkbox.Root>
      </List.Media>
      <List.Content className="min-w-0">
        <List.Title>Also allow {publisher.name}</List.Title>
        <List.Description className="wrap-anywhere">
          Adds {familiesText(publisher.providers, data?.actions ?? []) || "its actions"}, now or
          later.
        </List.Description>
        <RestrictionsNote providers={publisher.providers} />
      </List.Content>
    </List.Item>
  );
}

type AdvancedKind = "publishers" | "custom" | "existing";

const ADVANCED_KINDS: readonly AdvancedKind[] = ["publishers", "custom", "existing"];

function startOf(kind: AdvancedKind, defaults: readonly string[]): NewWalletScope {
  switch (kind) {
    case "publishers":
      return { kind: "default" };
    case "custom":
      return { kind, entries: defaults };
    case "existing":
      return { kind, address: "" };
    default:
      return kind satisfies never;
  }
}

function AdvancedChoice(props: {
  value: NewWalletScope;
  kind: AdvancedKind;
  defaults: readonly string[];
  disabled: boolean;
  onKind: (kind: AdvancedKind) => void;
  onChange: (choice: NewWalletScope) => void;
}) {
  const { value, kind } = props;

  return (
    <Collapsible.Root defaultOpen={value.kind === "existing"}>
      <Collapsible.Trigger>Advanced</Collapsible.Trigger>
      <Collapsible.Panel>
        <div className="flex flex-col gap-xs pt-xs">
          <RadioGroup
            value={kind}
            disabled={props.disabled}
            aria-label="Advanced choice"
            onValueChange={(next) => {
              const picked = ADVANCED_KINDS.find((one) => one === next);
              if (picked === undefined) return;

              props.onKind(picked);
              props.onChange(startOf(picked, props.defaults));
            }}
          >
            <AdvancedOption value="publishers" label="The publishers above" />
            <AdvancedOption value="custom" label="Write the rules" />
            <AdvancedOption value="existing" label="Join a scope that someone else controls" />
          </RadioGroup>
          {value.kind === "custom" && kind === "custom" && (
            <CustomEntries
              entries={value.entries}
              disabled={props.disabled}
              onChange={(entries) => props.onChange({ kind: "custom", entries })}
            />
          )}
          {value.kind === "existing" && (
            <ExistingList
              address={value.address}
              disabled={props.disabled}
              onChange={props.onChange}
            />
          )}
        </div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}

function AdvancedOption(props: { value: AdvancedKind; label: string }) {
  return (
    <Field.Item>
      <Radio.Root value={props.value}>
        <Radio.Indicator />
      </Radio.Root>
      <Field.Label>
        <span className="cap-trim">{props.label}</span>
      </Field.Label>
    </Field.Item>
  );
}

function ExistingList(props: {
  address: string;
  disabled: boolean;
  onChange: (choice: NewWalletScope) => void;
}) {
  return (
    <>
      <Input
        id="existing-scope"
        aria-label="Address of the scope"
        value={props.address}
        disabled={props.disabled}
        placeholder="Address of the scope"
        onChange={(event) => props.onChange({ kind: "existing", address: event.target.value })}
      />
      <Warning>
        Whoever controls this scope can change it unless it is frozen. A change can block every
        action of your bunker, withdrawals included, and leave you no way to move funds out.
      </Warning>
    </>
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
      <List.Root aria-label="Rules">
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
          aria-label="Rule to add"
          className="min-w-0 flex-1"
          value={text}
          disabled={props.disabled}
          placeholder="org:ore.com or interface:solana.org/token.transfer@^1"
          onChange={(event) => setText(event.target.value)}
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
