// Labels for the addresses that what the owner signs prints in full. The person labels them in one
// text of their own before signing the command, which then plans again with the new book and prints
// the labels. The command in the box stays as the person typed it while the labels land.

import { type CommandContext, topActing } from "@intents/command/context";
import type { Holding } from "@intents/command/model/holdings";
import { Address } from "@solana/ui/address";
import { Button } from "@solana/ui/button";
import { Input } from "@solana/ui/input";
import { Link } from "@solana/ui/link";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { labelProblem } from "@/AddLabel";
import type { LabeledAddress, Landed, WalletState } from "@/data";
import { labelRows } from "@/devnet/book-label";
import { useSession } from "@/devnet/session-context";
import type { LandedCommand, Phase, Preview } from "@/Flow";
import {
  landedUnnamed,
  namingInterface,
  roleText,
  type UnnamedAddress,
  type UnnamedContext,
  unnamedOf,
} from "@/model/unnamed";
import { TransactionFailure } from "@/TransactionFailure";
import { TOUCH_BUTTON } from "@/touch";

/// The landed card offers this many labels, then sends the person to the labels page.
const LANDED_OFFERS = 3;

/// The registry refuses these labels for an address other than the book's owner or native SOL.
const RESERVED = /^(none|your vault|my vault|vault \d+|sol)$/i;

interface Choice {
  row: UnnamedAddress;
  name: string;
  skipped: boolean;
}

type OnLanded = (landed: Landed) => void | Promise<void>;

function unnamedContext(
  context: CommandContext<WalletState>,
  holdings: readonly Holding[]
): UnnamedContext {
  const { wallet, offered } = context;
  return { wallet, offered, holdings, naming: namingInterface(context) };
}

/// Why the registry or the command would refuse each label that the person keeps, by address.
export function choiceProblems(
  choices: readonly Choice[],
  book: readonly LabeledAddress[]
): Map<string, string> {
  const kept = choices.filter((choice) => !choice.skipped);
  const taken = (choice: Choice) =>
    kept.some(
      (other) => other !== choice && other.name.toLowerCase() === choice.name.toLowerCase()
    );

  return new Map(
    kept.flatMap((choice) => {
      const problem =
        labelProblem(choice.name, book) ??
        (choice.name.includes(",") ? "A label here cannot hold a comma." : null) ??
        (RESERVED.test(choice.name) ? "The wallet keeps this label for itself." : null) ??
        (taken(choice) ? "Two addresses cannot have one label." : null);
      return problem === null ? [] : [[choice.row.address, problem] as const];
    })
  );
}

/// One row of the form: what the address is, its name, and a way to leave it out.
function ChoiceRow(props: {
  choice: Choice;
  problem: string | null;
  onChange: (c: Choice) => void;
}) {
  const { choice } = props;
  const { row } = choice;

  return (
    <li className="flex flex-wrap items-center gap-x-sm gap-y-2xs">
      <span className="flex min-w-0 flex-[1_1_160px] flex-col">
        <span className="type-body-sm text-strong">{roleText(row.role)}</span>
        <Address value={row.address} size="xs" />
      </span>
      {!choice.skipped && (
        <Input
          className="flex-[1_1_160px]"
          aria-label={`Label for ${row.shown.short}`}
          value={choice.name}
          onChange={(event) => props.onChange({ ...choice, name: event.target.value })}
        />
      )}
      <Button
        size="xs"
        variant="ghost"
        className={TOUCH_BUTTON}
        onClick={() => props.onChange({ ...choice, skipped: !choice.skipped })}
      >
        {choice.skipped ? "Label it" : "Skip"}
      </Button>
      {props.problem !== null && (
        <p role="alert" className="basis-full type-body-xs text-danger">
          {props.problem}
        </p>
      )}
    </li>
  );
}

/// The labels of `rows`, which the owner signs in one text. `named` lists the rows that start chosen,
/// or every row when it is absent.
export function LabelsForm(props: {
  rows: readonly UnnamedAddress[];
  named?: string;
  context: CommandContext<WalletState>;
  onLanded: OnLanded;
  onClose: () => void;
}) {
  const session = useSession();
  const [choices, setChoices] = useState<Choice[]>(() =>
    props.rows.map((row) => ({
      row,
      name: row.suggestion,
      skipped: props.named !== undefined && props.named !== row.address,
    }))
  );
  const [tried, setTried] = useState(false);
  const { book } = props.context.wallet;
  const problems = choiceProblems(choices, book);
  const kept = choices.filter((choice) => !choice.skipped);
  const saving = useMutation({
    mutationFn: async () => {
      const named = kept.map(({ row, name }) => ({ ...row, name }));
      await props.onLanded(await labelRows(session, props.context, named));
      props.onClose();
    },
  });

  const change = (next: Choice) => {
    saving.reset();
    setChoices(choices.map((choice) => (choice.row === next.row ? next : choice)));
  };

  return (
    <fieldset className="flex flex-col gap-xs" aria-label="Labels">
      <ul className="flex flex-col gap-xs">
        {choices.map((choice) => (
          <ChoiceRow
            key={choice.row.address}
            choice={choice}
            problem={tried ? (problems.get(choice.row.address) ?? null) : null}
            onChange={change}
          />
        ))}
      </ul>
      <p className="type-body-xs text-subtle">Anyone can see these labels.</p>
      {saving.isError && <TransactionFailure error={saving.error} />}
      <div className="flex flex-wrap gap-xs">
        <Button
          size="sm"
          disabled={saving.isPending || kept.length === 0}
          onClick={() => {
            setTried(true);
            if (problems.size === 0) saving.mutate();
          }}
        >
          {saving.isPending ? "Saving labels…" : kept.length === 1 ? "Save label" : "Save labels"}
        </Button>
        <Button size="sm" variant="ghost" disabled={saving.isPending} onClick={props.onClose}>
          Cancel
        </Button>
      </div>
    </fieldset>
  );
}

/// The line above a ready preview's buttons when what the owner signs prints addresses in full.
/// The person can sign without labeling them.
export function UnlabeledLine(props: {
  preview: Preview;
  phase: Phase;
  holdings: readonly Holding[];
  context: CommandContext<WalletState>;
  onLanded: OnLanded;
}) {
  const [open, setOpen] = useState(false);
  const { preview } = props;
  if (preview.kind !== "ready" || props.phase !== "draft") return null;

  const holdings = [...props.holdings, ...preview.added];
  const rows = unnamedOf(preview, unnamedContext(props.context, holdings));
  if (rows.length === 0) return null;

  const one = rows.length === 1;
  return (
    <div className="flex flex-col gap-sm rounded-item bg-brand-subtle p-sm">
      <div className="flex flex-wrap items-center justify-between gap-x-sm gap-y-xs">
        <span className="type-body-sm text-strong">
          {one
            ? "1 address has no label. Label it so what you sign is easier to read."
            : `${rows.length} addresses have no label. Label them so what you sign is easier to read.`}
        </span>
        {!open && (
          <Button
            size="sm"
            variant="secondary"
            className={TOUCH_BUTTON}
            onClick={() => setOpen(true)}
          >
            {one ? "Label it" : "Label them"}
          </Button>
        )}
      </div>
      {open && (
        <LabelsForm
          rows={rows}
          context={props.context}
          onLanded={props.onLanded}
          onClose={() => setOpen(false)}
        />
      )}
    </div>
  );
}

/// The labels that the landed card offers: the plan's addresses that still have no label, and the
/// tokens that the landing added.
export function LandedLabels(props: {
  landed: LandedCommand;
  context: CommandContext<WalletState>;
  onLanded: OnLanded;
}) {
  const [named, setNamed] = useState<string | null>(null);
  const { landed, context } = props;
  const after = topActing(context).holdings;
  const added = after.filter((holding) => !landed.before.some((was) => was.mint === holding.mint));
  const holdings = [...after, ...landed.before, ...landed.signed.added];
  const rows = landedUnnamed(landed.signed, added, unnamedContext(context, holdings));
  if (rows.length === 0) return null;

  const more = rows.length - LANDED_OFFERS;
  return (
    <div className="flex flex-col gap-xs">
      <div className="flex flex-wrap items-center gap-x-xs gap-y-2xs type-body-xs">
        {rows.slice(0, LANDED_OFFERS).map((row) => (
          <Button
            key={row.address}
            size="xs"
            variant="ghost"
            className={TOUCH_BUTTON}
            onClick={() => setNamed(row.address)}
          >
            Label {row.shown.kind === "suggested" ? row.shown.label : row.shown.short}
          </Button>
        ))}
        {more > 0 && <Link href="#labels">and {more} more</Link>}
      </div>
      {named !== null && (
        <LabelsForm
          key={named}
          rows={rows}
          named={named}
          context={context}
          onLanded={props.onLanded}
          onClose={() => setNamed(null)}
        />
      )}
    </div>
  );
}
