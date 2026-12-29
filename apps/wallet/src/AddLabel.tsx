import { isAddress } from "@intents/command/model/addresses";
import { RiAddLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { Suggestion } from "@solana/ui/suggestion";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { labelRow } from "@/devnet/book-label";
import { useSession } from "@/devnet/session-context";
import { Panel } from "@/Panel";

import type { LabeledAddress, Landed } from "./data";
import type { RowCommands } from "./RowActions";
import { TransactionFailure } from "./TransactionFailure";

/// The registry holds a label of 1 to this many characters.
export const MAX_LABEL_LENGTH = 30;

/// The address that `target` names: an address as it is, or a label of the book.
export function targetAddress(target: string, book: readonly LabeledAddress[]): string | null {
  const text = target.trim();
  if (isAddress(text)) return text;

  return book.find((entry) => entry.name === text)?.address ?? null;
}

/// Why the registry would refuse the label, or `null` when it takes it. A person sees this before
/// the owner signs anything.
export function labelFormProblems(
  name: string,
  target: string,
  book: readonly LabeledAddress[]
): { name: string | null; target: string | null } {
  return {
    name: labelProblem(name, book),
    target: targetAddress(target, book) === null ? "Enter an address or a label." : null,
  };
}

/// The registry holds each label of a book once, in any case.
export function labelProblem(name: string, book: readonly LabeledAddress[]): string | null {
  if (name.length === 0 || name.length > MAX_LABEL_LENGTH)
    return `A label has 1 to ${MAX_LABEL_LENGTH} characters.`;

  if (!/^[ -~]+$/.test(name) || /[|{}]/.test(name) || name.trim() !== name)
    return "Use plain letters, digits and punctuation, without |, { or }, and no space at the start or end.";

  if (book.some((entry) => entry.name.toLowerCase() === name.toLowerCase()))
    return "You already have this label.";

  return null;
}

interface Props {
  book: readonly LabeledAddress[];
  commands: RowCommands;
  /** Whether the registry's definitions loaded. The label action comes from them. */
  offered: boolean;
  onLanded: (landed: Landed) => void | Promise<void>;
}

/// A "+" button that opens a form for one new label in the owner's own book, which the owner signs
/// like any other command.
export function AddLabel(props: Props) {
  const [open, setOpen] = useState(false);

  return (
    <div className="flex flex-col gap-md">
      <Suggestion.Root aria-label="Label actions">
        <Suggestion.Item
          icon={<RiAddLine aria-hidden />}
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          Add a label
        </Suggestion.Item>
      </Suggestion.Root>
      {open && <LabelForm {...props} onClose={() => setOpen(false)} />}
    </div>
  );
}

function LabelForm(props: Props & { onClose: () => void }) {
  const session = useSession();
  const [name, setName] = useState("");
  const [target, setTarget] = useState("");
  const [tried, setTried] = useState(false);
  const problems = labelFormProblems(name, target, props.book);
  const adding = useMutation({
    mutationFn: async () => {
      const address = targetAddress(target, props.book);
      if (address === null) return;

      const row = { kind: "address" as const, address, name };
      await props.onLanded(await labelRow(session, props.commands.context, row));
      props.onClose();
    },
  });

  const submit = () => {
    setTried(true);
    if (problems.name === null && problems.target === null) adding.mutate();
  };

  return (
    <Panel variant="elevated" size="sm">
      <Card.Title>Add a label</Card.Title>
      <Field.Root>
        <Field.Label>Label</Field.Label>
        <Input
          value={name}
          placeholder="Alice"
          onChange={(e) => {
            setName(e.target.value);
            adding.reset();
          }}
        />
        {tried && problems.name !== null && (
          <p role="alert" className="type-body-xs text-danger">
            {problems.name}
          </p>
        )}
      </Field.Root>
      <Field.Root>
        <Field.Label>Address or label</Field.Label>
        <Input
          value={target}
          placeholder="Paste an address, or a label"
          onChange={(e) => {
            setTarget(e.target.value);
            adding.reset();
          }}
        />
        {tried && problems.target !== null && (
          <p role="alert" className="type-body-xs text-danger">
            {problems.target}
          </p>
        )}
      </Field.Root>
      {adding.isError && <TransactionFailure error={adding.error} />}
      <div className="flex flex-wrap items-center gap-xs">
        <Button disabled={adding.isPending || !props.offered} onClick={submit}>
          {adding.isPending ? "Signing…" : "Add label"}
        </Button>
        <Button variant="ghost" disabled={adding.isPending} onClick={props.onClose}>
          Cancel
        </Button>
        {!props.offered && <p className="type-body-xs text-subtle">Waiting for the registry…</p>}
      </div>
    </Panel>
  );
}
