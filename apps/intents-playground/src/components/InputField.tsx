import { isAddress } from "@intents/client/encoding";
import type { Input as InterfaceInput } from "@intents/client/service";
import { Badge } from "@solana/ui/badge";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { Textarea } from "@solana/ui/textarea";
import { useState } from "react";
import type { Wallet } from "@/api";
import type { Chaining } from "@/chained";
import { AddLabel } from "@/components/AddLabel";
import { ChainField } from "@/components/ChainField";
import { type Choice, ChoiceSelect } from "@/components/ChoiceSelect";
import type { FormValues } from "@/intent";
import { entryKind, inputKind, type Suggestion } from "@/labels";

interface Props {
  input: InterfaceInput;
  values: FormValues;
  wallets: Wallet[];
  /// The entries of the interface's suggestions list, or `null` when it names none.
  suggestions: Suggestion[] | null;
  chaining: Chaining;
  onChange: (name: string, value: string) => void;
}

/// The value of the choice that lets the person type an address.
const OTHER = "other";
/// The value of the choice that leaves an optional input out. A select item needs a value.
const NONE = "none";

/// The choices that an input offers: the suggested entries of the input's kind, each with its
/// publisher. Without them, an address takes the wallets. Any other value is typed.
function choices(
  input: InterfaceInput,
  wallets: Wallet[],
  suggestions: Suggestion[] | null
): Choice[] {
  const kind = entryKind(input);
  const suggested = (suggestions ?? [])
    .filter((entry) => entry.kind === kind)
    .map((entry) => ({ label: `${entry.label} · ${entry.publisher}`, value: entry.address }));

  if (suggested.length > 0) {
    return suggested;
  }

  return input.type === "address"
    ? wallets.map((wallet) => ({ label: wallet.name, value: wallet.address }))
    : [];
}

/// A nested intent, as the request writes it.
const INTENT_EXAMPLE = `{
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/system.token.transfer@^1",
  "inputs": { "from": "…", "to": "…", "mint": "11111111111111111111111111111111", "amount": "100000000" }
}`;

function InputLabel(props: { name: string; tags: string[] }) {
  return (
    <Field.Label className="flex flex-wrap items-center gap-xs">
      {props.name}
      {props.tags.map((tag) => (
        <Badge key={tag}>{tag}</Badge>
      ))}
    </Field.Label>
  );
}

export function InputField(props: Props) {
  const { input, values, onChange } = props;

  if (input.type === "intent") {
    return (
      <Field.Root>
        <InputLabel name={input.name} tags={["intent"]} />
        <Field.Description>
          The intent that this one states, in base units. The message shows its outcome and
          guarantees.
        </Field.Description>
        <Textarea
          rows={6}
          className="type-mono-xs"
          value={values[input.name] ?? ""}
          placeholder={INTENT_EXAMPLE}
          onChange={(event) => onChange(input.name, event.target.value)}
        />
      </Field.Root>
    );
  }

  return <ValueField {...props} />;
}

/// An input whose value is one value: a choice of known ones, or typed.
function ValueField({ input, values, wallets, suggestions, chaining, onChange }: Props) {
  const sources = chaining.sources[input.name] ?? [];
  const picked = chaining.picked[input.name] ?? null;
  const value = values[input.name] ?? "";
  const offered = choices(input, wallets, suggestions);
  const typed = value !== "" && !offered.some((choice) => choice.value === value);
  const [custom, setCustom] = useState(typed);
  const showText = custom || typed;
  const tags = [
    ...(input.signer ? ["signer"] : []),
    ...(input.optional ? ["optional"] : []),
    input.type,
  ];
  const malformed =
    (input.type === "address" || input.type === "mint") &&
    value.trim() !== "" &&
    !isAddress(value.trim());

  return (
    <Field.Root invalid={malformed}>
      <InputLabel name={input.name} tags={tags} />
      {input.amountMint !== null && picked === null && (
        <Field.Description>{amountHint(input.amountMint)}</Field.Description>
      )}

      {sources.length > 0 && (
        <ChainField
          input={input.name}
          sources={sources}
          picked={picked}
          onPick={(from) => chaining.pick(input.name, from)}
        />
      )}
      {picked === null && (
        <>
          <ValueControl
            input={input}
            value={value}
            offered={offered}
            showText={showText}
            onCustom={setCustom}
            onChange={(next) => onChange(input.name, next)}
          />
          <Field.Error match={malformed}>{input.name} is not a base58 address.</Field.Error>
        </>
      )}
      {(input.type === "address" || input.type === "mint") && (
        <AddLabel address={value.trim()} kind={inputKind(input)} />
      )}
    </Field.Root>
  );
}

/// A choice of the offered values with a typed address as the last choice, or a typed value.
function ValueControl(props: {
  input: InterfaceInput;
  value: string;
  offered: Choice[];
  showText: boolean;
  onCustom: (custom: boolean) => void;
  onChange: (value: string) => void;
}) {
  const { input, value } = props;

  if (props.offered.length === 0) {
    return (
      <Input
        value={value}
        placeholder={input.optional ? "Optional" : ""}
        onChange={(event) => props.onChange(event.target.value)}
      />
    );
  }

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <ChoiceSelect
        ariaLabel={input.name}
        choices={[
          ...(input.optional ? [{ label: "None", value: NONE }] : []),
          ...props.offered,
          { label: "Other address", value: OTHER },
        ]}
        value={props.showText ? OTHER : value === "" && input.optional ? NONE : value}
        onChange={(next) => {
          props.onCustom(next === OTHER);
          props.onChange(next === OTHER || next === NONE ? "" : next);
        }}
      />
      {props.showText && (
        <Input
          value={value}
          aria-label={`${input.name} address`}
          placeholder="Base58 address"
          onChange={(event) => props.onChange(event.target.value)}
        />
      )}
    </div>
  );
}

function amountHint(mint: string): string {
  return mint.startsWith("{outputs.")
    ? "A decimal, such as 1.5. The service reads the decimals of the account that the implementation binds to the mint."
    : "A decimal, such as 1.5. The service reads the mint's decimals.";
}
