import type { LabelEntry } from "@intents/client/service";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Sidebar } from "@solana/ui/sidebar";
import type { ReactNode } from "react";
import { LoadFailure } from "@/components/LoadFailure";
import { Pending } from "@/components/Pending";
import { shortAddress } from "@/known";
import { labelRuns } from "@/label-runs";
import { batches, bookProblem, missingFrom } from "@/labels";
import {
  useBook,
  useBunker,
  useLabelList,
  useLabelRun,
  useSuggestionLists,
  useSuggestions,
} from "@/queries";

/// The Vector wallet's book, whose labels its signed text prints, then each organization list that an
/// interface names in `suggestions`. A list only suggests input values, and no message prints it.
export function LabelsSection() {
  const lists = useSuggestionLists();

  return (
    <Sidebar.Group>
      <Sidebar.GroupLabel>Labels</Sidebar.GroupLabel>
      <Book />
      {lists.map((id) => (
        <SuggestionList key={id} id={id} />
      ))}
    </Sidebar.Group>
  );
}

/// A line of the labels section, on the sidebar's label line.
function Note(props: { children: ReactNode }) {
  return (
    <div className="px-sm py-2xs type-body-xs text-subtle whitespace-normal">{props.children}</div>
  );
}

function Book() {
  const bunker = useBunker().data ?? null;
  const book = useBook();
  const entries = book.data?.entries ?? [];

  if (bunker === null) {
    return <Note>Connect a wallet to read its Vector wallet's labels.</Note>;
  }

  return (
    <Sidebar.Section defaultOpen>
      <Sidebar.Item render={<Sidebar.SectionTrigger />} title={bunker.systemWallet}>
        My labels
        <span className="type-body-xs text-muted">{entries.length}</span>
      </Sidebar.Item>
      <Sidebar.SectionPanel>
        {book.isLoading && (
          <Note>
            <Pending>Reading your labels…</Pending>
          </Note>
        )}
        {book.error !== null && (
          <Note>
            <LoadFailure
              what="Your labels did not load."
              error={book.error}
              onRetry={book.refetch}
            />
          </Note>
        )}
        {book.data !== undefined && entries.length === 0 && (
          <Note>
            Your book holds no labels yet, so the text that you sign shows each address in full.
          </Note>
        )}
        {entries.map((entry) => (
          <LabelRow key={entry.address} entry={entry} publisher={null} />
        ))}
      </Sidebar.SectionPanel>
    </Sidebar.Section>
  );
}

function SuggestionList({ id }: { id: string }) {
  const list = useLabelList(id);
  const suggestions = useSuggestions(id) ?? [];
  const book = useBook().data ?? null;
  const runOpen = useLabelRun() !== null;
  const missing = book === null ? [] : missingFrom(book.entries, suggestions);
  const taken = suggestions.filter(
    (entry) => book !== null && bookProblem(book.entries, entry) !== null
  ).length;

  return (
    <Sidebar.Section>
      <Sidebar.Item render={<Sidebar.SectionTrigger />} title={list.data?.address}>
        {id}
        <span className="type-body-xs text-muted">{suggestions.length}</span>
      </Sidebar.Item>
      <Sidebar.SectionPanel>
        {list.isLoading && (
          <Note>
            <Pending>Reading the list…</Pending>
          </Note>
        )}
        {list.error !== null && (
          <Note>
            <LoadFailure what="The list did not load." error={list.error} onRetry={list.refetch} />
          </Note>
        )}
        <Note>Suggestions for input pickers. No message prints them.</Note>
        {list.data !== undefined && suggestions.length === 0 && <Note>The list is empty.</Note>}
        {suggestions.map((entry) => (
          <LabelRow key={entry.address} entry={entry} publisher={entry.publisher} />
        ))}

        {book !== null && suggestions.length > 0 && (
          <Note>
            <div className="flex flex-col items-start gap-2xs">
              <Button
                size="sm"
                variant="secondary"
                disabled={missing.length === 0 || runOpen}
                onClick={() => labelRuns.start(batches(missing))}
              >
                Save all to my labels
              </Button>
              {saveNote(missing.length, batches(missing).length, taken)}
            </div>
          </Note>
        )}
      </Sidebar.SectionPanel>
    </Sidebar.Section>
  );
}

/// "4 new, in 1 intent. 1 skipped: your book gives its label to another address."
function saveNote(missing: number, intents: number, taken: number): string {
  const added =
    missing === 0
      ? "Nothing new."
      : `${missing} new, in ${intents} intent${intents === 1 ? "" : "s"}.`;
  const skipped =
    taken === 0 ? "" : ` ${taken} skipped: your book gives the label to another address.`;

  return `${added}${skipped}`;
}

function LabelRow({ entry, publisher }: { entry: LabelEntry; publisher: string | null }) {
  return (
    <div className="flex min-w-0 flex-col gap-3xs px-sm py-2xs" title={entry.address}>
      <div className="flex min-w-0 items-center gap-xs">
        <span className="min-w-0 truncate type-body-sm text-strong">{entry.label}</span>
        {publisher !== null && <Badge>{publisher}</Badge>}
      </div>
      <div className="type-body-xs text-subtle">
        {entry.kind} · {shortAddress(entry.address)}
      </div>
    </div>
  );
}
