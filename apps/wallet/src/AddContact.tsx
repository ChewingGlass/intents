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

import type { Contact, Landed } from "./data";
import type { RowCommands } from "./RowActions";
import { TransactionFailure } from "./TransactionFailure";

/// The registry holds a label of 1 to this many characters.
export const MAX_CONTACT_NAME = 30;

/// The address that `target` names: an address as it is, or the name of a contact in the book.
export function targetAddress(target: string, book: readonly Contact[]): string | null {
  const text = target.trim();
  if (isAddress(text)) return text;

  return book.find((entry) => entry.name === text)?.address ?? null;
}

/// Why the registry would refuse the contact, or `null` when it takes it. A person sees this before
/// the owner signs anything.
export function contactProblems(
  name: string,
  target: string,
  book: readonly Contact[]
): { name: string | null; target: string | null } {
  return {
    name: nameProblem(name, book),
    target:
      targetAddress(target, book) === null ? "Enter an address or the name of a contact." : null,
  };
}

/// The registry holds each label of a book once, in any case.
export function nameProblem(name: string, book: readonly Contact[]): string | null {
  if (name.length === 0 || name.length > MAX_CONTACT_NAME)
    return `A name holds 1 to ${MAX_CONTACT_NAME} characters.`;

  if (!/^[ -~]+$/.test(name) || /[|{}]/.test(name) || name.trim() !== name)
    return "A name is printable ASCII without |, { or }, and does not start or end with a space.";

  if (book.some((entry) => entry.name.toLowerCase() === name.toLowerCase()))
    return "Your book already holds this name.";

  return null;
}

interface Props {
  book: readonly Contact[];
  commands: RowCommands;
  /** Whether the registry's definitions loaded. The label action comes from them. */
  offered: boolean;
  onLanded: (landed: Landed) => void | Promise<void>;
}

/// A "+" button that opens a form for one new contact. The contact is a label in the owner's own
/// book, which the owner signs like any other command.
export function AddContact(props: Props) {
  const [open, setOpen] = useState(false);

  return (
    <div className="flex flex-col gap-md">
      <Suggestion.Root aria-label="Contact actions">
        <Suggestion.Item
          icon={<RiAddLine aria-hidden />}
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          Add contact
        </Suggestion.Item>
      </Suggestion.Root>
      {open && <ContactForm {...props} onClose={() => setOpen(false)} />}
    </div>
  );
}

function ContactForm(props: Props & { onClose: () => void }) {
  const session = useSession();
  const [name, setName] = useState("");
  const [target, setTarget] = useState("");
  const [tried, setTried] = useState(false);
  const problems = contactProblems(name, target, props.book);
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
      <Card.Title>Add a contact</Card.Title>
      <Field.Root>
        <Field.Label>Name</Field.Label>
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
        <Field.Label>Address or contact</Field.Label>
        <Input
          value={target}
          placeholder="Paste an address, or a contact's name"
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
        <Field.Description>
          The name is a label in your book, so the texts you sign print it. Anyone can read it
          onchain.
        </Field.Description>
      </Field.Root>
      {adding.isError && <TransactionFailure error={adding.error} />}
      <div className="flex gap-xs">
        <Button disabled={adding.isPending || !props.offered} onClick={submit}>
          {adding.isPending ? "Signing the contact…" : "Add contact"}
        </Button>
        <Button variant="ghost" disabled={adding.isPending} onClick={props.onClose}>
          Cancel
        </Button>
      </div>
    </Panel>
  );
}
