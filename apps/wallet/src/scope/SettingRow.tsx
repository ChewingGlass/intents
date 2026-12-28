// One bunker-wide setting: its value in a sentence, what it protects against, and a Change button
// that opens its one editor. The editor states its value as a story, so the story adapter checks it
// and the confirmation says its consequence.

import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { type ReactNode, useState } from "react";

import type { StoryId } from "@/model/story-definitions";
import { storyChange } from "@/model/story-edits";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { useScopePage } from "./scope-page-context";

export interface SettingEditor {
  story: StoryId;
  /// The story's blank that the input fills, or `null` for a story without one.
  blank: { name: string; label: string; placeholder: string } | null;
  title: (value: string) => string;
}

export function SettingRow(props: {
  title: string;
  value: ReactNode;
  protects: string;
  editors: readonly SettingEditor[];
  /// Why the setting cannot change now, or `null`.
  locked: string | null;
}) {
  const [open, setOpen] = useState(false);

  return (
    <List.Item className="flex-col items-stretch">
      <div className="flex flex-wrap items-start gap-xs">
        <List.Content className="min-w-0 flex-1">
          <List.Title>{props.title}</List.Title>
          <List.Description className="wrap-anywhere text-strong">{props.value}</List.Description>
          <List.Description className="wrap-anywhere">{props.protects}</List.Description>
          {props.locked !== null && <List.Description>{props.locked}</List.Description>}
        </List.Content>
        {props.editors.length > 0 && props.locked === null && (
          <Button
            size="xs"
            variant="secondary"
            aria-expanded={open}
            aria-label={`Change ${props.title.toLowerCase()}`}
            onClick={() => setOpen(!open)}
          >
            {open ? "Close" : "Change"}
          </Button>
        )}
      </div>
      {open &&
        props.editors.map((editor) => (
          <EditorOf key={editor.story} editor={editor} onClose={() => setOpen(false)} />
        ))}
    </List.Item>
  );
}

function EditorOf(props: { editor: SettingEditor; onClose: () => void }) {
  const { editor } = props;
  const page = useScopePage();
  const [value, setValue] = useState("");
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const values = editor.blank === null ? {} : { [editor.blank.name]: value.trim() };
  const change = page.world === undefined ? null : storyChange(editor.story, values, page.world);
  const title = editor.title(value.trim());

  if (proposed !== null)
    return (
      <ChangeConfirm
        change={proposed}
        scope={page.own}
        onLanded={page.onLanded}
        onClose={() => {
          setProposed(null);
          props.onClose();
        }}
      />
    );

  return (
    <div className="flex flex-col gap-2xs pt-xs">
      {editor.blank !== null && (
        <Field.Root>
          <Field.Label>{editor.blank.label}</Field.Label>
          <Input
            id={`setting-${editor.story}`}
            value={value}
            placeholder={editor.blank.placeholder}
            onChange={(event) => setValue(event.target.value)}
          />
        </Field.Root>
      )}
      {change?.kind === "refused" && (editor.blank === null || value.trim() !== "") && (
        <p className="type-body-xs text-subtle">{change.reason}</p>
      )}
      <Button
        size="sm"
        className="self-start"
        disabled={change?.kind !== "ready"}
        onClick={() =>
          change?.kind === "ready" &&
          setProposed({ title, edits: change.edits, effect: change.effect })
        }
      >
        {title}
      </Button>
    </div>
  );
}
