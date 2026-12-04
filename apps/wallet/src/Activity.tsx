// The vault's activity: its landed transactions as the service reads them from devnet, with what
// this session did on top until devnet lists it.

import type { HistoryEntry, HistoryIntent } from "@sdp/intents-client/service";
import { Button } from "@solana/ui/button";
import { Collapsible } from "@solana/ui/collapsible";
import { Link } from "@solana/ui/link";
import { Timeline } from "@solana/ui/timeline";
import { useQuery } from "@tanstack/react-query";

import { short } from "@/addresses";
import type { Activity, WalletState } from "@/data";
import { describeUnknown } from "@/devnet/errors";
import { displayOf, type Naming } from "@/devnet/guarantees";
import { useHistory } from "@/devnet/queries";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { TextBox } from "@/SignedText";
import { formatAmount } from "@/tokens";

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

export function ActivityList(props: { activity: Activity[]; wallet: WalletState }) {
  const history = useHistory(props.wallet.vault);
  const entries = history.data?.pages.flatMap((page) => page.transactions) ?? [];
  const listed = new Set(entries.map((entry) => entry.signature));
  const unlisted = props.activity.filter(
    (entry) => entry.signature === undefined || !listed.has(entry.signature)
  );
  const empty = entries.length === 0 && unlisted.length === 0;

  return (
    <section className="flex flex-col gap-xs" aria-labelledby="activity">
      <h2 id="activity" className="type-heading-xs text-strong">
        Activity
      </h2>
      {history.isError && (
        <p className="type-body-xs text-danger">
          Devnet did not answer: {describeUnknown(history.error)}
        </p>
      )}
      {empty && history.isPending && (
        <p className="type-body-sm text-subtle">Reading the vault's activity…</p>
      )}
      {empty && history.isSuccess && (
        <p className="type-body-sm text-subtle">What you do in this session shows here.</p>
      )}
      <Timeline.Root line aria-label="Activity">
        {unlisted.map((entry) => (
          <Timeline.Item key={entry.signature ?? `${entry.time}-${entry.title}`}>
            <Timeline.Indicator />
            <Timeline.Content>
              <Timeline.Title>{entry.title}</Timeline.Title>
              <Timeline.Description>{entry.description}</Timeline.Description>
            </Timeline.Content>
            <Timeline.Time>{entry.time}</Timeline.Time>
          </Timeline.Item>
        ))}
        {entries.map((entry) => (
          <HistoryItem key={entry.signature} entry={entry} wallet={props.wallet} />
        ))}
      </Timeline.Root>
      {history.hasNextPage && (
        <Button
          size="sm"
          variant="secondary"
          className="self-start"
          disabled={history.isFetchingNextPage}
          onClick={() => void history.fetchNextPage()}
        >
          {history.isFetchingNextPage ? "Reading…" : "Show more"}
        </Button>
      )}
    </section>
  );
}

function HistoryItem(props: { entry: HistoryEntry; wallet: WalletState }) {
  const { entry } = props;
  const intents = entry.kind === "intents" ? entry.intents : [];
  const title = useTitle(entry, props.wallet);
  const outcome =
    entry.status === "failed" ? `Failed: ${entry.error ?? "devnet refused it"}` : "Landed";

  return (
    <Timeline.Item status={entry.status === "failed" ? "failed" : "done"}>
      <Timeline.Indicator />
      <Timeline.Content>
        <Timeline.Title className="wrap-anywhere">{title}</Timeline.Title>
        <Timeline.Description>
          {outcome} in <Link href={EXPLORER(entry.signature)}>{short(entry.signature)}</Link>
        </Timeline.Description>
        {intents.length > 0 && <SignedTexts intents={intents} />}
      </Timeline.Content>
      <Timeline.Time>{timeOf(entry.blockTime)}</Timeline.Time>
    </Timeline.Item>
  );
}

/// The text that the owner signed for each intent, behind a disclosure.
function SignedTexts(props: { intents: HistoryIntent[] }) {
  return (
    <Collapsible.Root className="mt-2xs">
      <Collapsible.Trigger>Signed text</Collapsible.Trigger>
      <Collapsible.Panel>
        <div className="flex flex-col gap-xs pt-xs">
          {props.intents.map((intent) => (
            <SignedTextOf key={textKey(intent)} intent={intent} />
          ))}
        </div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}

const textKey = (intent: HistoryIntent) =>
  `${intent.implementation}-${intent.message ?? intent.error ?? intent.decodeError}`;

function SignedTextOf(props: { intent: HistoryIntent }) {
  const { intent } = props;
  const reason = intent.error ?? intent.decodeError ?? "the service did not render it";

  if (intent.message === undefined) {
    return <p className="type-body-xs text-subtle">The wallet cannot show this text: {reason}</p>;
  }

  return (
    <div className="flex flex-col gap-2xs">
      <TextBox text={intent.message} />
      {intent.signed === false && (
        <p className="type-body-xs text-subtle">
          This text uses the vault's labels as they are now. The text that you signed named some
          addresses differently.
        </p>
      )}
    </div>
  );
}

/// The interfaces' displays with the vault's names, such as "Send 1 SOL to bob". The service's
/// display shows until the page reads the interfaces.
function useTitle(entry: HistoryEntry, wallet: Naming): string {
  const intents = entry.kind === "intents" ? entry.intents : [];
  const served = intents.map(servedDisplay).join(", then ");
  const named = useQuery({
    queryKey: ["activity-title", entry.signature, namingKey(wallet)],
    queryFn: () => Promise.all(intents.map((intent) => namedDisplay(intent, wallet))),
    enabled: intents.length > 0,
    staleTime: Number.POSITIVE_INFINITY,
  });

  if (entry.kind === "other") return otherTitle(entry.lamportsChange);

  return named.data?.join(", then ") ?? served;
}

async function namedDisplay(intent: HistoryIntent, wallet: Naming): Promise<string> {
  if (intent.interface === undefined || intent.inputs === undefined) return servedDisplay(intent);

  try {
    return (
      (await displayOf({ interface: intent.interface, inputs: intent.inputs }, wallet)) ||
      servedDisplay(intent)
    );
  } catch {
    return servedDisplay(intent);
  }
}

function servedDisplay(intent: HistoryIntent): string {
  return intent.display ?? intent.interface ?? "An intent that the wallet cannot read";
}

/// What changes the names in a title: the book, the multisigs, and the held mints.
function namingKey(wallet: Naming): string {
  return JSON.stringify([
    wallet.book.map((entry) => [entry.address, entry.name]),
    wallet.multisigs.map((multisig) => [multisig.address, multisig.name]),
    wallet.holdings.map((holding) => holding.mint),
  ]);
}

/// A transaction with no intent, by what it did to the vault's SOL.
function otherTitle(lamportsChange: string | null): string {
  const change = lamportsChange === null ? 0 : Number(lamportsChange) / LAMPORTS_PER_SOL;
  if (change > 0) return `Received ${formatAmount(change, 9)} SOL`;
  if (change < 0) return `Sent ${formatAmount(-change, 9)} SOL`;

  return "Transaction";
}

/// The time of day today, such as `14:05`, and the date before it on another day.
function timeOf(blockTime: number | null): string {
  if (blockTime === null) return "";

  const at = new Date(blockTime * 1000);
  const time = at.toLocaleTimeString("en-US", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
  if (at.toDateString() === new Date().toDateString()) return time;

  return `${at.toLocaleDateString("en-US", { month: "short", day: "numeric" })}, ${time}`;
}
