import { isAddress } from "@intents/client/encoding";
import { Button } from "@solana/ui/button";
import { Input } from "@solana/ui/input";
import { useId, useState } from "react";
import { shortAddress } from "@/known";
import { labelRuns } from "@/label-runs";
import { bookProblem, holds, kindProblem, labelProblem, ownLabelProblem } from "@/labels";
import { nameOf } from "@/names";
import { useBook, useBunker, useListEntries, useWallets } from "@/queries";

const KINDS = ["wallet", "mint", "vault"];

/// A button that opens a form to name `address` in the Vector wallet's book, or the book's label with a
/// button to change it. It shows only in bunker mode.
export function AddLabel({ address, kind }: { address: string; kind: string }) {
  const [open, setOpen] = useState(false);
  const bunker = useBunker().data ?? null;
  const current = useBook().data?.entries.find((entry) => entry.address === address) ?? null;

  if (bunker === null || !isAddress(address)) return null;

  if (open) {
    return <LabelForm key={address} address={address} kind={kind} onClose={() => setOpen(false)} />;
  }

  return (
    <div className="flex flex-wrap items-center gap-xs">
      {current !== null && (
        <span className="type-body-xs text-subtle">
          Your book names it <strong className="text-strong">{current.label}</strong>.
        </span>
      )}
      <Button size="xs" variant="ghost" onClick={() => setOpen(true)}>
        {current === null ? "Add label" : "Change label"}
      </Button>
    </div>
  );
}

/// One label for the Vector wallet's book. It starts from the book's label, then from the name that the
/// page shows. The book can load after the form opens, so only a typed value is state. Saving it runs
/// one `labels.add` in a dialog.
export function LabelForm(props: { address: string; kind: string; onClose: () => void }) {
  const book = useBook().data?.entries ?? [];
  const systemWallet = useBunker().data?.systemWallet ?? null;
  const wallets = useWallets().data ?? [];
  const entries = useListEntries();
  const current = book.find((entry) => entry.address === props.address);
  const [typedLabel, setLabel] = useState<string | null>(null);
  const [typedKind, setKind] = useState<string | null>(null);
  const [tried, setTried] = useState(false);
  const label = typedLabel ?? current?.label ?? nameOf(props.address, wallets, entries) ?? "";
  const kind = typedKind ?? current?.kind ?? props.kind;
  const kindsId = useId();

  const entry = { address: props.address, label, kind };
  const problem =
    labelProblem(label) ??
    (systemWallet === null ? null : ownLabelProblem(entry, systemWallet)) ??
    kindProblem(kind) ??
    bookProblem(book, entry) ??
    (holds(book, entry) ? "Your book already holds this label." : null);

  const save = () => {
    setTried(true);

    if (problem === null) {
      labelRuns.start([[entry]]);
      props.onClose();
    }
  };

  return (
    <form
      className="flex min-w-0 flex-col gap-xs rounded-item bg-emphasized p-sm"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      <p className="type-body-sm-strong text-strong" title={props.address}>
        Label {shortAddress(props.address)} in your book
      </p>
      {current !== undefined && (
        <p className="type-body-xs text-subtle">
          Your book names it {current.label}. A new label replaces it.
        </p>
      )}

      <div className="flex flex-wrap gap-xs">
        <Input
          className="min-w-0 flex-1"
          aria-label="Label"
          placeholder="Label, such as Treasury"
          value={label}
          onChange={(event) => setLabel(event.target.value)}
        />
        <Input
          className="w-32"
          aria-label="Kind"
          list={kindsId}
          value={kind}
          onChange={(event) => setKind(event.target.value)}
        />
        <datalist id={kindsId}>
          {KINDS.map((listed) => (
            <option key={listed} value={listed} />
          ))}
        </datalist>
      </div>

      {problem !== null && (tried || typedLabel !== null) && (
        <p className="type-body-xs text-danger">{problem}</p>
      )}

      <div className="flex justify-end gap-xs">
        <Button size="sm" variant="ghost" onClick={props.onClose}>
          Cancel
        </Button>
        <Button size="sm" variant="secondary" type="submit">
          Add label
        </Button>
      </div>
    </form>
  );
}
