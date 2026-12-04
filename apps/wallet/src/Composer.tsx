import { RiCodeSSlashLine } from "@remixicon/react";
import { Autocomplete } from "@solana/ui/autocomplete";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Combobox } from "@solana/ui/combobox";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { NumberField } from "@solana/ui/number-field";
import { Select } from "@solana/ui/select";
import { Spinner } from "@solana/ui/spinner";
import { type ReactNode, useEffect, useRef, useState } from "react";

import {
  type Completion,
  complete,
  isTypedSentence,
  type Prediction,
  predict,
  type Scope,
} from "./completions";
import {
  type Action,
  type ActionId,
  amountUnit,
  EMPTY_SLOTS,
  earnedIn,
  offeredStakeTarget,
  offeredStakeTargets,
  type Slots,
  sentence,
  spentFrom,
  type WalletState,
} from "./data";
import type { Phase, Preview } from "./Flow";
import type { GenericAction, GenericField } from "./generic";
import { providersFor, swapTargets } from "./providers";
import { SignedText } from "./SignedText";
import { balance, formatAmount, isKnown, TOKENS } from "./tokens";
import { type Problems, problemsOf, tokenOptions } from "./validate";

interface PickerProps {
  wallet: WalletState;
  scope: Scope;
  icons: Record<Action["id"], ReactNode>;
  onPick: (completion: Completion) => void;
}

/// The typing box. Its ghost text predicts the next word, and Tab or ArrowRight accepts it. Enter
/// on a typed sentence that fills every slot opens the action with focus on Sign. Enter on a typed
/// sentence with a slot still empty opens the action and keeps the sentence in the box. The form
/// then follows each change to the sentence, until the sentence stops naming that action.
export function IntentPicker(props: PickerProps) {
  const [query, setQuery] = useState("");
  const [caretAtEnd, setCaretAtEnd] = useState(true);
  const [followed, setFollowed] = useState<Action | null>(null);
  const completions = complete(query, props.wallet, props.scope);
  const prediction = caretAtEnd ? predict(query, props.wallet, props.scope) : null;

  const change = (next: string) => {
    setQuery(next);
    if (followed === null) return;

    const [top] = complete(next, props.wallet, props.scope);
    const stillNamed =
      top !== undefined &&
      top.action.interface === followed.interface &&
      isTypedSentence(next, top.action);
    if (stillNamed) props.onPick(top);
    else setFollowed(null);
  };

  const pick = (completion: Completion | null, details: { event: Event; cancel: () => void }) => {
    if (completion === null) return;

    const typed = details.event instanceof KeyboardEvent;
    const filled = { ...EMPTY_SLOTS, ...completion.slots };
    const ready = Object.keys(problemsOf(completion.action, filled, props.wallet)).length === 0;
    if (typed && !ready && isTypedSentence(query, completion.action)) {
      details.cancel();
      setFollowed(completion.action);
      props.onPick(completion);
      return;
    }

    setQuery("");
    setFollowed(null);
    props.onPick({ ...completion, focusSign: typed && ready });
  };

  return (
    <Combobox.Root
      items={completions}
      filter={null}
      value={null}
      inputValue={query}
      onInputValueChange={change}
      onValueChange={pick}
      itemToStringLabel={(completion: Completion) => completion.label}
      itemToStringValue={(completion: Completion) => completion.id}
      openOnInputClick
      autoHighlight
    >
      <Combobox.InputGroup size="lg">
        <GhostedInput
          query={query}
          prediction={prediction}
          placeholder={
            props.scope.kind === "wallet" ? "Send, swap, stake, launch…" : "Send, add a member…"
          }
          onAccept={(text) => change(query + text)}
          onCaret={setCaretAtEnd}
        />
        <Combobox.Trigger aria-label="Show everything this vault can do" />
      </Combobox.InputGroup>
      <Combobox.Portal>
        <Combobox.Positioner>
          <Combobox.Popup>
            <Combobox.Empty>Nothing on devnet matches. Try send, swap or stake.</Combobox.Empty>
            <Combobox.List>
              {(completion: Completion) => (
                <Combobox.Item key={completion.id} value={completion}>
                  <span className="text-subtle" aria-hidden>
                    {props.icons[completion.action.id]}
                  </span>
                  <span className="cap-trim">{completion.label}</span>
                </Combobox.Item>
              )}
            </Combobox.List>
          </Combobox.Popup>
        </Combobox.Positioner>
      </Combobox.Portal>
    </Combobox.Root>
  );
}

/// The picker's input, with the prediction drawn after the typed text. The overlay copies the text
/// invisibly, so the ghost starts where the caret is, and follows the input's horizontal scroll.
function GhostedInput(props: {
  query: string;
  prediction: Prediction | null;
  placeholder: string;
  onAccept: (text: string) => void;
  onCaret: (atEnd: boolean) => void;
}) {
  const overlay = useRef<HTMLSpanElement>(null);
  const followScroll = (input: HTMLInputElement) => {
    if (overlay.current !== null) overlay.current.scrollLeft = input.scrollLeft;
  };
  const ghost = props.prediction?.text ?? "";

  return (
    <span className="relative flex min-w-12 flex-1 self-stretch">
      <Combobox.Input
        placeholder={props.placeholder}
        aria-label="What do you want to do?"
        className="w-full"
        onKeyDown={(event) => {
          const input = event.currentTarget;
          const atEnd = input.selectionStart === input.value.length;
          const accepts =
            (event.key === "Tab" && !event.shiftKey) || (event.key === "ArrowRight" && atEnd);
          if (!accepts || ghost === "") return;

          event.preventDefault();
          event.preventBaseUIHandler();
          props.onAccept(ghost);
        }}
        onSelect={(event) => {
          const input = event.currentTarget;
          props.onCaret(input.selectionStart === input.value.length);
          followScroll(input);
        }}
        onScroll={(event) => followScroll(event.currentTarget)}
      />
      {props.prediction !== null && (
        <span
          ref={overlay}
          aria-hidden
          className="pointer-events-none absolute inset-0 flex items-center overflow-hidden whitespace-pre"
        >
          <span className="invisible">{props.query}</span>
          <span className="text-muted">{ghost}</span>
          {props.prediction.hint !== "" && (
            <span className="text-muted italic opacity-70">{props.prediction.hint}</span>
          )}
        </span>
      )}
    </span>
  );
}

interface BuilderProps {
  action: Action;
  /** Moves focus to Sign, so a second Enter signs once the text is ready. */
  focusSign: boolean;
  slots: Slots;
  wallet: WalletState;
  icon: ReactNode;
  developer: boolean;
  phase: Phase;
  preview: Preview;
  onSlots: (slots: Slots) => void;
  onSign: () => void;
  onCancel: () => void;
  onHow: () => void;
}

const waiting = (phase: Exclude<Phase, "draft" | "done">, wallet: string) =>
  phase === "signing" ? `Waiting for ${wallet}…` : "Landing on devnet…";

export function SentenceBuilder(props: BuilderProps) {
  const signButton = useRef<HTMLButtonElement>(null);
  const editable = props.phase === "draft";
  const problems = problemsOf(props.action, props.slots, props.wallet);
  const blocked = Object.values(problems).length > 0 || props.preview.kind !== "ready";
  const shownProblems = Object.fromEntries(
    Object.entries(problems).filter(([slot]) => props.slots[slot as keyof Slots] !== "")
  ) as Problems;

  useEffect(() => {
    if (props.focusSign) signButton.current?.focus();
  }, [props.focusSign]);

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Row className="flex-wrap">
        <span className="flex items-center gap-xs">
          <span className="text-subtle" aria-hidden>
            {props.icon}
          </span>
          <Card.Title>{props.action.title}</Card.Title>
        </span>
        <Button variant="ghost" size="sm" trim="end" onClick={props.onHow}>
          <RiCodeSSlashLine aria-hidden />
          Show how this works
        </Button>
      </Card.Row>

      {editable ? (
        <SentenceSlots {...props} problems={shownProblems} />
      ) : (
        <p className="type-body-lg text-strong wrap-anywhere">
          {sentence(props.action, props.slots, props.wallet)}
        </p>
      )}

      {editable && <SlotNote {...props} problem={Object.values(shownProblems)[0]} />}

      <SignedPreview {...props} />

      {props.phase === "draft" && (
        <div className="flex flex-wrap gap-2xs">
          <Button ref={signButton} disabled={blocked} focusableWhenDisabled onClick={props.onSign}>
            Sign in {props.wallet.ownerWallet}
          </Button>
          <Button variant="tertiary" onClick={props.onCancel}>
            Cancel
          </Button>
        </div>
      )}

      {(props.phase === "signing" || props.phase === "landing") && (
        <Button disabled className="self-start">
          <Spinner aria-hidden />
          {waiting(props.phase, props.wallet.ownerWallet)}
        </Button>
      )}
    </Card.Root>
  );
}

/// The exact text the wallet will show, and what the transaction checks onchain.
function SignedPreview(props: BuilderProps) {
  const { preview } = props;

  switch (preview.kind) {
    case "incomplete":
      return null;
    case "unsupported":
      return <p className="type-body-sm text-subtle">This action does not run on devnet yet.</p>;
    case "planning":
      return (
        <span className="flex items-center gap-xs type-body-sm text-subtle">
          <Spinner aria-hidden />
          Asking the registry for the text you sign
        </span>
      );
    case "failed":
      return <p className="signed-text type-body-sm text-danger">{preview.message}</p>;
    case "ready":
      return (
        <SignedText
          planned={preview.planned}
          guarantees={preview.guarantees}
          signed={props.phase !== "draft"}
          developer={props.developer}
        />
      );
  }
}

/// A problem with a value the person entered, or else the balance the amount spends from. An empty
/// slot keeps Review off without showing an error.
function SlotNote(props: BuilderProps & { problem: string | undefined }) {
  if (props.problem !== undefined)
    return <p className="type-body-xs text-danger">{props.problem}</p>;

  const note = balanceNote(props.action, props.slots, props.wallet);
  return note === null ? null : <p className="type-body-xs text-subtle">{note}</p>;
}

/// What the amount spends from, once the slots say which asset that is, and what it gets back.
function balanceNote(action: Action, slots: Slots, wallet: WalletState): string | null {
  const unit = amountUnit(action, slots);
  const source = spentFrom(action, wallet, slots);
  const held = `${formatAmount(balance(source.holdings, unit))} ${unit} in ${source.owner}`;

  switch (action.id) {
    case "withdraw":
      if (wallet.earn.length === 0) return "Nothing lent yet";
      return slots.token === ""
        ? null
        : `${formatAmount(earnedIn(wallet, slots.token))} ${slots.token} lent`;
    case "swap":
    case "deposit":
    case "send":
    case "propose":
    case "stake":
    case "launch":
      return unit === "" ? null : held;
    default:
      return null;
  }
}

/// What the provider slot is called in each generic action's sentence.
const PROVIDER_LABEL: Partial<Record<Action["id"], string>> = {
  swap: "Venue",
  deposit: "Vault",
  withdraw: "Vault",
  launch: "Launchpad",
  mint: "Standard",
  createToken: "Token program",
};

type SlotProps = BuilderProps & { problems: Problems };

function setter(props: SlotProps) {
  return <K extends keyof Slots>(key: K, value: Slots[K]) =>
    props.onSlots({ ...props.slots, [key]: value });
}

/// The token a swap, send, lend or withdraw spends. A new token clears a receive token and a venue
/// that no longer fit.
function TokenSlot(props: SlotProps) {
  const { slots, wallet } = props;

  return (
    <InlineSelect
      label="Token"
      value={slots.token}
      options={tokenOptions(props.action, slots, wallet)}
      onChange={(value) => {
        const toToken = swapTargets(value, wallet).includes(slots.toToken) ? slots.toToken : "";
        props.onSlots({ ...slots, token: value, toToken, provider: "" });
      }}
    />
  );
}

function ToTokenSlot(props: SlotProps) {
  const { slots } = props;

  return (
    <InlineSelect
      label="Token to receive"
      placeholder="token"
      value={slots.toToken}
      options={swapTargets(slots.token, props.wallet)}
      disabled={slots.token === ""}
      onChange={(v) => props.onSlots({ ...slots, toToken: v, provider: "" })}
    />
  );
}

/// The implementations that can run the action with the slots so far.
function ProviderSlot(props: SlotProps) {
  const providers = providersFor(props.action, props.slots, props.wallet);

  return (
    <InlineSelect
      label={PROVIDER_LABEL[props.action.id] ?? "Provider"}
      value={props.slots.provider}
      options={[...new Set(providers.map((p) => p.name))]}
      disabled={providers.length === 0}
      onChange={(v) => setter(props)("provider", v)}
    />
  );
}

function StakeWithSlot(props: SlotProps) {
  const { wallet } = props;

  return (
    <InlineSelect
      label="Validator or pool"
      value={props.slots.stakeWith}
      options={offeredStakeTargets(wallet).map((target) => target.name)}
      group={(name) =>
        offeredStakeTarget(wallet, name)?.kind === "pool" ? "Liquid staking" : "Validators"
      }
      format={(name) => {
        const target = offeredStakeTarget(wallet, name);
        return target?.kind === "pool" ? `${name} for ${target.token}` : name;
      }}
      onChange={(v) => setter(props)("stakeWith", v)}
    />
  );
}

function StakePositionSlot(props: SlotProps) {
  const { stakes } = props.wallet;

  return (
    <InlineSelect
      label="Stake"
      value={props.slots.position}
      options={stakes.filter((s) => s.status !== "deactivating").map((s) => s.id)}
      format={(id) => {
        const stake = stakes.find((s) => s.id === id);
        return stake === undefined ? id : `${stake.amount} SOL with ${stake.validator}`;
      }}
      onChange={(v) => setter(props)("position", v)}
    />
  );
}

function RecipientSlot(props: SlotProps) {
  return (
    <NameOrAddressSlot
      label="Recipient"
      placeholder="Contact or address"
      empty="No contact has that name. Paste an address."
      value={props.slots.recipient}
      names={props.wallet.book.map((entry) => entry.name)}
      invalid={props.problems.recipient !== undefined}
      onChange={(v) => setter(props)("recipient", v)}
    />
  );
}

function TextSlot(
  props: SlotProps & {
    slot: "label" | "name" | "symbol";
    label: string;
    width: string;
    upper?: boolean;
  }
) {
  const value = props.slots[props.slot];

  return (
    <Input
      size="sm"
      className={props.width}
      aria-label={props.label}
      placeholder={props.label.toLowerCase()}
      value={value}
      data-invalid={props.problems[props.slot] !== undefined && value !== "" ? "" : undefined}
      onChange={(e) =>
        setter(props)(
          props.slot,
          props.upper ? e.target.value.toUpperCase().trim() : e.target.value
        )
      }
    />
  );
}

function AddressSlot(props: SlotProps) {
  return (
    <Input
      size="sm"
      className="w-72 max-w-full"
      aria-label="Address"
      placeholder="Paste an address"
      value={props.slots.recipient}
      data-invalid={props.problems.recipient !== undefined ? "" : undefined}
      onChange={(e) => setter(props)("recipient", e.target.value.trim())}
    />
  );
}

/// The action's sentence, with each slot as an inline control that accepts only its own type.
/// A generic action's inputs, one labelled field each. A list takes values separated by commas.
function GenericFields(props: SlotProps & { action: GenericAction }) {
  const set = (name: string, value: string) =>
    props.onSlots({ ...props.slots, values: { ...props.slots.values, [name]: value } });

  return (
    <div className="flex flex-col gap-sm">
      <p className="type-body-sm text-subtle">{props.action.description}</p>
      {props.action.fields.map((field) => (
        <Field.Root key={field.name} className="min-w-0">
          <Field.Label>
            {field.label}
            {field.optional ? " (optional)" : ""}
          </Field.Label>
          {field.kind === "flag" ? (
            <InlineSelect
              label={field.label}
              value={props.slots.values[field.name] ?? ""}
              options={["yes", "no"]}
              onChange={(value) => set(field.name, value)}
            />
          ) : (
            <Input
              size="sm"
              className="w-full"
              aria-label={field.label}
              placeholder={FIELD_HINTS[field.kind]}
              value={props.slots.values[field.name] ?? ""}
              onChange={(e) => set(field.name, e.target.value)}
            />
          )}
        </Field.Root>
      ))}
      {props.problems.values !== undefined && (
        <p className="type-body-xs text-subtle">{props.problems.values}</p>
      )}
    </div>
  );
}

const FIELD_HINTS: Record<Exclude<GenericField["kind"], "flag">, string> = {
  address: "a Solana address",
  addresses: "addresses, separated by commas",
  amount: "an amount, such as 1.5",
  integer: "a whole number",
  text: "text",
  texts: "values, separated by commas",
};

function SentenceSlots(props: SlotProps) {
  if (props.action.id === "generic") return <GenericFields {...props} action={props.action} />;

  const multisig = (
    <strong key="multisig" className="type-body-lg-strong">
      {props.slots.multisig}
    </strong>
  );
  const amount = (
    <AmountSlot key="amount" {...props} onAmount={(value) => setter(props)("amount", value)} />
  );
  const token = <TokenSlot key="token" {...props} />;
  const provider = <ProviderSlot key="provider" {...props} />;
  const recipient = <RecipientSlot key="recipient" {...props} />;
  const said = sentence(props.action, props.slots, props.wallet);

  const parts: Record<ActionId, ReactNode[]> = {
    send: ["Send", amount, token, "to", recipient],
    swap: ["Swap", amount, token, "for", <ToTokenSlot key="toToken" {...props} />, "on", provider],
    stake: ["Stake", amount, "SOL with", <StakeWithSlot key="stakeWith" {...props} />],
    unstake: ["Unstake", <StakePositionSlot key="position" {...props} />],
    deposit: ["Earn on", amount, token, "with", provider],
    withdraw: ["Withdraw", amount, token, "from", provider],
    launch: [
      "Launch",
      <TextSlot key="name" {...props} slot="name" label="Name" width="w-40" />,
      "as",
      <TextSlot key="symbol" {...props} slot="symbol" label="Symbol" width="w-28" upper />,
      "on",
      provider,
      "and buy",
      amount,
      "SOL of it",
    ],
    createToken: [
      "Create",
      <TextSlot key="name" {...props} slot="name" label="Name" width="w-40" />,
      "as",
      <TextSlot key="symbol" {...props} slot="symbol" label="Symbol" width="w-28" upper />,
      "with",
      provider,
      "and mint",
      amount,
      "of it",
    ],
    mintToken: ["Mint", amount, token, "to", recipient],
    mint: [
      "Mint a collectible named",
      <TextSlot key="name" {...props} slot="name" label="Name" width="w-48" />,
      "with",
      provider,
    ],
    propose: ["Propose that", multisig, "sends", amount, token, "to", recipient],
    approve: [said],
    execute: [said],
    addMember: ["Propose that", multisig, "adds", recipient, "as a member"],
    contact: [
      "Name",
      <AddressSlot key="address" {...props} />,
      "as",
      <TextSlot key="label" {...props} slot="label" label="Name" width="w-40" />,
    ],
  };

  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-xs gap-y-2xs type-body-lg text-strong wrap-anywhere">
      {(parts[props.action.id] ?? []).map((part, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: an action's sentence parts never reorder.
        <span key={index} className="max-w-full">
          {part}
        </span>
      ))}
    </div>
  );
}

function AmountSlot(
  props: BuilderProps & { problems: Problems; onAmount: (value: string) => void }
) {
  const unit = amountUnit(props.action, props.slots);
  const decimals = isKnown(unit) ? Math.min(TOKENS[unit].decimals, 6) : 6;
  const value = props.slots.amount === "" ? null : Number.parseFloat(props.slots.amount);

  return (
    <NumberField.Root
      value={value}
      min={0}
      format={{ maximumFractionDigits: decimals }}
      onValueChange={(next) => props.onAmount(next === null ? "" : String(next))}
      className="w-32"
    >
      <NumberField.Group
        size="sm"
        variant="outlined"
        data-invalid={props.problems.amount !== undefined ? "" : undefined}
      >
        <NumberField.Input aria-label="Amount" placeholder="0" className="text-start" />
      </NumberField.Group>
    </NumberField.Root>
  );
}

/// An empty value shows the slot's name in place of a pick, so nothing is chosen for the person.
function InlineSelect(props: {
  label: string;
  placeholder?: string;
  value: string;
  options: string[];
  disabled?: boolean;
  format?: (option: string) => string;
  /** Splits the options under headings, in the order the options first name them. */
  group?: (option: string) => string;
  onChange: (value: string) => void;
}) {
  const items = props.options.map((option) => ({
    value: option,
    label: props.format?.(option) ?? option,
    group: props.group?.(option) ?? "",
  }));
  const groups = [...new Set(items.map((item) => item.group))];
  const itemsOf = (group: string) =>
    items
      .filter((item) => item.group === group)
      .map((item) => (
        <Select.Item key={item.value} value={item.value}>
          <Select.ItemIndicator />
          <Select.ItemText>{item.label}</Select.ItemText>
        </Select.Item>
      ));

  return (
    <Select.Root
      items={items}
      value={props.value === "" ? null : props.value}
      disabled={props.disabled}
      onValueChange={(value) => value && props.onChange(value)}
    >
      <Select.Trigger variant="ghost" size="sm" aria-label={props.label}>
        <Select.Value placeholder={props.placeholder ?? props.label.toLowerCase()} />
        <Select.Icon />
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner>
          <Select.Popup>
            <Select.List>
              {props.group === undefined
                ? itemsOf("")
                : groups.map((group) => (
                    <Select.Group key={group}>
                      <Select.GroupLabel>{group}</Select.GroupLabel>
                      {itemsOf(group)}
                    </Select.Group>
                  ))}
            </Select.List>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

/// Names the vault knows first, and any pasted address. The address is checked, not trusted.
function NameOrAddressSlot(props: {
  label: string;
  placeholder: string;
  empty: string;
  value: string;
  names: string[];
  invalid: boolean;
  onChange: (value: string) => void;
}) {
  return (
    <Autocomplete.Root
      items={props.names}
      value={props.value}
      onValueChange={(value) => props.onChange(value.trim())}
      openOnInputClick
    >
      <Autocomplete.InputGroup
        size="sm"
        variant="outlined"
        className="w-52"
        data-invalid={props.invalid ? "" : undefined}
      >
        <Autocomplete.Input aria-label={props.label} placeholder={props.placeholder} />
        <Autocomplete.Clear aria-label={`Clear ${props.label.toLowerCase()}`} />
      </Autocomplete.InputGroup>
      <Autocomplete.Portal>
        <Autocomplete.Positioner>
          <Autocomplete.Popup>
            <Autocomplete.Empty>{props.empty}</Autocomplete.Empty>
            <Autocomplete.List>
              {(name: string) => (
                <Autocomplete.Item key={name} value={name}>
                  {name}
                </Autocomplete.Item>
              )}
            </Autocomplete.List>
          </Autocomplete.Popup>
        </Autocomplete.Positioner>
      </Autocomplete.Portal>
    </Autocomplete.Root>
  );
}
