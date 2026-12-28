// The story box: "What do you want this bunker to do or not do?" The command engine suggests the
// stories and fills their blanks from real data, as the command bar does for actions. A filled
// story shows its effect and opens its confirmation.

import { acceptedRow } from "@intents/command/accept";
import type { CommandContext } from "@intents/command/context";
import { hintAt, type Suggestion } from "@intents/command/suggest";
import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { type KeyboardEvent, type RefObject, useState } from "react";

import type { WalletState } from "@/data";
import { unavailableFor } from "@/model/story-definitions";
import { storyChange } from "@/model/story-edits";
import { parsedStory } from "@/model/story-parse";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { useScopePage } from "./scope-page-context";

const MAX_ROWS = 8;

const sentence = (text: string) => {
  const trimmed = text.trim();

  return trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
};

export function StoryBox(props: {
  context: CommandContext<WalletState>;
  text: string;
  onText: (text: string) => void;
  inputRef: RefObject<HTMLInputElement | null>;
}) {
  const { context, text } = props;
  const page = useScopePage();
  const [caret, setCaret] = useState(text.length);
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const at = Math.min(caret, text.length);
  const hint = hintAt(text, at, context);
  const rows = hint.items.slice(0, MAX_ROWS);
  const write = (next: string, nextCaret: number) => {
    props.onText(next);
    setCaret(nextCaret);
  };
  const accept = (item: Suggestion) => {
    const { placement } = acceptedRow(text, hint, item.insert, context);
    write(placement.text, placement.caret);
    props.inputRef.current?.focus();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const [first] = rows;
    if (event.key !== "Tab" || first === undefined || event.shiftKey) return;

    event.preventDefault();
    accept(first);
  };

  if (proposed !== null)
    return (
      <ChangeConfirm
        change={proposed}
        scope={page.own}
        onLanded={page.onLanded}
        onClose={() => {
          setProposed(null);
          write("", 0);
        }}
      />
    );

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <Field.Root>
        <Field.Label>What do you want this bunker to do or not do?</Field.Label>
        <Input
          id="story-box"
          ref={props.inputRef}
          value={text}
          role="combobox"
          aria-expanded={rows.length > 0}
          aria-autocomplete="list"
          autoComplete="off"
          disabled={page.readOnly !== null}
          placeholder="Such as: only send to my contacts"
          onChange={(event) =>
            write(event.target.value, event.target.selectionStart ?? event.target.value.length)
          }
          onSelect={(event) => setCaret(event.currentTarget.selectionStart ?? text.length)}
          onKeyDown={onKeyDown}
        />
        {page.readOnly !== null && <Field.Description>{page.readOnly}</Field.Description>}
      </Field.Root>
      {text !== "" && (
        <StoryRows rows={rows} label={hint.header?.label ?? "Suggestions"} onAccept={accept} />
      )}
      <StoryOutcome text={text} context={context} onPropose={setProposed} />
    </div>
  );
}

function StoryRows(props: {
  rows: readonly Suggestion[];
  label: string;
  onAccept: (item: Suggestion) => void;
}) {
  if (props.rows.length === 0) return null;

  return (
    <List.Root role="listbox" aria-label={props.label}>
      {props.rows.map((item) => (
        <List.Item
          key={item.id}
          role="option"
          aria-selected={false}
          className="cursor-pointer"
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => props.onAccept(item)}
        >
          <List.Content className="min-w-0">
            <List.Title className="wrap-anywhere">{item.label}</List.Title>
            {item.detail !== "" && (
              <List.Description className="wrap-anywhere">{item.detail}</List.Description>
            )}
          </List.Content>
        </List.Item>
      ))}
    </List.Root>
  );
}

/// The effect of the story that the text states, the reason it cannot run, or the goals that are
/// not possible yet that the text names.
function StoryOutcome(props: {
  text: string;
  context: CommandContext<WalletState>;
  onPropose: (change: ProposedChange) => void;
}) {
  const { world } = useScopePage();
  const parsed = parsedStory(props.text, props.context);
  if (parsed === null)
    return unavailableFor(props.text).map((story) => (
      <p key={story.title} role="status" className="type-body-xs text-subtle">
        Not possible yet: {story.title.toLowerCase()}. {story.reason}
      </p>
    ));

  if (world === undefined) return <p className="type-body-xs text-subtle">Reading the catalog…</p>;

  const change = storyChange(parsed.story, parsed.values, world);
  if (change.kind === "refused")
    return (
      <p role="status" className="type-body-xs text-subtle">
        {change.reason}
      </p>
    );

  return (
    <div className="flex flex-col gap-2xs">
      {change.effect.map((line) => (
        <p key={line} className="type-body-sm wrap-anywhere">
          {line}
        </p>
      ))}
      <Button
        size="sm"
        className="self-start"
        onClick={() =>
          props.onPropose({
            title: sentence(props.text),
            edits: change.edits,
            effect: change.effect,
          })
        }
      >
        Review this change
      </Button>
    </div>
  );
}
