// A vault's activity: its landed transactions as the service reads them from devnet, with what
// this session did on top until devnet lists it. The Vector account's vault and a multisig's Squads vault
// both show it, because the service reads the history of any address.

import { short } from "@intents/command/model/addresses";
import { formatAmount } from "@intents/command/model/holdings";
import { SCOPE_LABEL_KIND } from "@intents/command/model/live";
import { withoutVersion } from "@intents/command/model/offered";
import { Button } from "@solana/ui/button";
import { Collapsible } from "@solana/ui/collapsible";
import { Link } from "@solana/ui/link";
import { Timeline } from "@solana/ui/timeline";
import { Fragment } from "react";
import { DevnetError } from "@/DevnetError";
import type { Activity, WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import { describeUnknown } from "@/devnet/errors";
import type { HistoryEntry, HistoryIntent } from "@/devnet/history";
import { useHistory } from "@/devnet/queries";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { typedTitle } from "@/model/display-title";
import { NamedText } from "@/NamedText";
import { addressesIn, historyParts, inputAddresses } from "@/names";
import { TextBox } from "@/SignedText";

interface ActivityProps {
  /** The address whose landed transactions the list shows. */
  vault: string;
  /** What this session did that names the vault, until devnet lists it. */
  activity: Activity[];
  wallet: WalletState;
  /** The text of a list with no entry. */
  emptyText: string;
}

export function ActivityList(props: ActivityProps) {
  const history = useHistory(props.vault);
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
        <DevnetError
          reason={describeUnknown(history.error)}
          retrying={history.isRefetching}
          onRetry={() => void history.refetch()}
        />
      )}
      {empty && history.isPending && <p className="type-body-sm text-subtle">Loading activity…</p>}
      {empty && history.isSuccess && <p className="type-body-sm text-subtle">{props.emptyText}</p>}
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
  const outcome =
    entry.status === "failed" ? `Failed: ${entry.error ?? "devnet refused it"}` : "Landed";

  return (
    <Timeline.Item status={entry.status === "failed" ? "failed" : "done"}>
      <Timeline.Indicator />
      <Timeline.Content>
        <Timeline.Title className="wrap-anywhere">
          <HistoryTitle entry={entry} wallet={props.wallet} />
        </Timeline.Title>
        <Timeline.Description>
          {outcome} in{" "}
          <Link href={explorerTransaction(entry.signature)}>{short(entry.signature)}</Link>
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
      <Collapsible.Trigger>What you signed</Collapsible.Trigger>
      <Collapsible.Panel>
        <div className="flex flex-col gap-xs pt-xs">
          {props.intents.map((intent, index) => (
            <SignedTextOf key={intentKey(intent, index)} intent={intent} />
          ))}
        </div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}

/// Two intents of one transaction can fail to decode alike, so the key holds the intent's position.
export const intentKey = (intent: HistoryIntent, index: number) =>
  `${index}-${intent.implementation}-${intent.message ?? intent.error ?? intent.decodeError}`;

function SignedTextOf(props: { intent: HistoryIntent }) {
  const { intent } = props;
  const reason = intent.error ?? intent.decodeError ?? "the service did not render it";

  if (intent.message === undefined) {
    return (
      <p className="type-body-xs text-subtle">The wallet cannot show what you signed: {reason}</p>
    );
  }

  return (
    <div className="flex flex-col gap-2xs">
      <TextBox text={intent.message} />
      {intent.signed === false && (
        <p className="type-body-xs text-subtle">
          Your labels changed since you signed, so this shows full addresses.
        </p>
      )}
    </div>
  );
}

/// The displays that the service rendered, such as "Send 1 SOL to Coinbase". An intent that names one of
/// the person's multisigs starts with the multisig's name.
function HistoryTitle(props: { entry: HistoryEntry; wallet: WalletState }) {
  const { entry } = props;
  if (entry.kind === "other") return otherTitle(entry.lamportsChange);

  return entry.intents.map((intent, index) => (
    <Fragment key={intentKey(intent, index)}>
      {index > 0 && ", then "}
      <ServedDisplay intent={intent} wallet={props.wallet} />
    </Fragment>
  ));
}

/// The display in the words that the owner typed, as the preview and the landed card write it.
export function historyDisplay(intent: HistoryIntent, wallet: WalletState): string {
  const { display, interface: interfaceId, inputs } = intent;
  if (display === undefined) return interfaceId ?? "An action that the wallet cannot read";
  if (interfaceId === undefined || inputs === undefined) return display;

  const typed = { interface: interfaceId, implementation: intent.implementation ?? "", inputs };
  return typedTitle(display, [typed], wallet);
}

function ServedDisplay(props: { intent: HistoryIntent; wallet: WalletState }) {
  const { intent, wallet } = props;
  const multisig = multisigOf(intent, wallet);
  // The signed text holds the whole address of a nested action, whose inputs the row lacks.
  const printed = [...inputAddresses(intent.inputs ?? {}), ...addressesIn(intent.message ?? "")];
  const parts = historyParts(historyDisplay(intent, wallet), wallet, printed);

  return (
    <>
      {multisig !== undefined && `${multisig}: `}
      <NamedText parts={parts} copy={false} />
    </>
  );
}

/// The name of the multisig that an input of the intent's interface names, by the input's label kind.
function multisigOf(intent: HistoryIntent, wallet: WalletState): string | undefined {
  const definition = wallet.offered?.definitions.get(withoutVersion(intent.interface ?? ""));
  const named = (definition?.inputs ?? [])
    .filter((input) => input.labelKind === SCOPE_LABEL_KIND)
    .map((input) => intent.inputs?.[input.name]);

  return wallet.multisigs.find((multisig) => named.includes(multisig.address))?.name;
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
