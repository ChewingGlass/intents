// The vault's activity: its landed transactions as the service reads them from devnet, with what
// this session did on top until devnet lists it. Each event is one line, and its details and signed
// text open on demand.

import {
  type RemixiconComponentType,
  RiArrowDownLine,
  RiArrowUpLine,
  RiCheckLine,
  RiCloseLine,
  RiFlashlightLine,
} from "@remixicon/react";
import type { HistoryEntry, HistoryIntent } from "@sdp/intents-client/service";
import { type ReactNode, useState } from "react";

import { short } from "@/addresses";
import type { Activity, WalletState } from "@/data";
import { describeUnknown } from "@/devnet/errors";
import { useHistory } from "@/devnet/queries";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { featuredIcon } from "@/Intent";
import { SCOPE_LABEL_KIND } from "@/model/live";
import { withoutVersion } from "@/model/offered";
import { inputAddresses, namedText } from "@/names";
import { TextBox } from "@/SignedText";
import { formatAmount } from "@/tokens";

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

type Icon = RemixiconComponentType;

export function ActivityList(props: { activity: Activity[]; wallet: WalletState }) {
  const history = useHistory(props.wallet.vault);
  const entries = history.data?.pages.flatMap((page) => page.transactions) ?? [];
  const listed = new Set(entries.map((entry) => entry.signature));
  const unlisted = props.activity.filter(
    (entry) => entry.signature === undefined || !listed.has(entry.signature)
  );
  const empty = entries.length === 0 && unlisted.length === 0;

  return (
    <>
      <h2 id="activity" className="bk-heading mb-2">
        Activity
      </h2>
      {history.isError && (
        <p className="text-[13px] text-bk-danger">
          Devnet did not answer: {describeUnknown(history.error)}
        </p>
      )}
      {empty && history.isPending && (
        <p className="text-[14px] text-bk-subtle">Reading the vault's activity…</p>
      )}
      {empty && history.isSuccess && (
        <p className="text-[14px] text-bk-subtle">What you do in this session shows here.</p>
      )}
      <ul aria-labelledby="activity" className="flex flex-col">
        {unlisted.map((entry) => (
          <Row
            key={entry.signature ?? `${entry.time}-${entry.title}`}
            icon={RiCheckLine}
            text={entry.title}
            outcome="held"
            time={entry.time}
            fresh
          >
            <p className="text-[13px] text-bk-subtle">
              {entry.description}
              {entry.signature !== undefined && (
                <>
                  {" · "}
                  <a href={EXPLORER(entry.signature)}>{short(entry.signature)}</a>
                </>
              )}
            </p>
          </Row>
        ))}
        {entries.map((entry) => (
          <HistoryRow key={entry.signature} entry={entry} wallet={props.wallet} />
        ))}
      </ul>
      {history.hasNextPage && (
        <button
          type="button"
          className="bk-focus mt-2 min-h-9 cursor-pointer self-start rounded-full border border-bk-line px-3.5 text-[14px]"
          disabled={history.isFetchingNextPage}
          onClick={() => void history.fetchNextPage()}
        >
          {history.isFetchingNextPage ? "Reading…" : "Show more"}
        </button>
      )}
    </>
  );
}

const OUTCOME = {
  held: { label: "Held", tone: "text-bk-brand", icon: RiCheckLine },
  failed: { label: "Failed", tone: "text-bk-danger", icon: RiCloseLine },
};

/// One event on one line. A click opens its details under it.
function Row(props: {
  icon: Icon;
  text: string;
  outcome: keyof typeof OUTCOME | null;
  time: string;
  fresh?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const outcome = props.outcome === null ? null : OUTCOME[props.outcome];
  const Shown = props.icon;

  return (
    <li className={`-mx-2 rounded-[10px] px-2 ${props.fresh === true ? "bg-bk-gets" : ""}`}>
      <button
        type="button"
        aria-expanded={open}
        className="bk-focus flex min-h-12 w-full cursor-pointer items-center gap-3 text-start"
        onClick={() => setOpen(!open)}
      >
        <span className="flex size-8 shrink-0 items-center justify-center rounded-full bg-bk-page">
          <Shown aria-hidden className="size-4" />
        </span>
        <span className="min-w-0 flex-1 truncate">{props.text}</span>
        {outcome !== null && (
          <span className={`flex shrink-0 items-center gap-1 text-[12px] ${outcome.tone}`}>
            <outcome.icon aria-hidden className="size-3.5" />
            {outcome.label}
          </span>
        )}
        <span className="min-w-[52px] shrink-0 text-end text-[13px] text-bk-subtle tabular-nums">
          {props.time}
        </span>
      </button>
      {open && <div className="flex flex-col gap-2 pb-3 ps-11">{props.children}</div>}
    </li>
  );
}

function HistoryRow(props: { entry: HistoryEntry; wallet: WalletState }) {
  const { entry } = props;
  const intents = entry.kind === "intents" ? entry.intents : [];
  const failed = entry.status === "failed";

  return (
    <Row
      icon={iconOf(entry)}
      text={titleOf(entry, props.wallet)}
      outcome={failed ? "failed" : entry.kind === "intents" ? "held" : null}
      time={timeOf(entry.blockTime)}
    >
      <p className="text-[13px] text-bk-subtle">
        {failed ? `Failed: ${entry.error ?? "devnet refused it"}` : "Landed"} in{" "}
        <a href={EXPLORER(entry.signature)}>{short(entry.signature)}</a>
      </p>
      {intents.map((intent) => (
        <SignedTextOf key={textKey(intent)} intent={intent} />
      ))}
    </Row>
  );
}

const textKey = (intent: HistoryIntent) =>
  `${intent.implementation}-${intent.message ?? intent.error ?? intent.decodeError}`;

function SignedTextOf(props: { intent: HistoryIntent }) {
  const { intent } = props;
  const reason = intent.error ?? intent.decodeError ?? "the service did not render it";

  if (intent.message === undefined) {
    return <p className="text-[13px] text-bk-subtle">The wallet cannot show this text: {reason}</p>;
  }

  return (
    <div className="flex flex-col gap-1">
      <TextBox text={intent.message} />
      {intent.signed === false && (
        <p className="text-[13px] text-bk-subtle">
          This text uses the vault's labels as they are now. The text that you signed named some
          addresses differently.
        </p>
      )}
    </div>
  );
}

/// The featured icon of the first intent's interface, or the direction of the vault's SOL.
function iconOf(entry: HistoryEntry): Icon {
  if (entry.kind === "other") {
    const change = Number(entry.lamportsChange ?? 0);
    return change > 0 ? RiArrowDownLine : change < 0 ? RiArrowUpLine : RiFlashlightLine;
  }

  const [first] = entry.intents;
  return featuredIcon(withoutVersion(first?.interface ?? "")) ?? RiFlashlightLine;
}

/// The displays that the service rendered, such as "Send 1 SOL to bob". An intent that names one of
/// the person's multisigs starts with the multisig's name.
function titleOf(entry: HistoryEntry, wallet: WalletState): string {
  if (entry.kind === "other") return otherTitle(entry.lamportsChange);

  return entry.intents.map((intent) => servedDisplay(intent, wallet)).join(", then ");
}

function servedDisplay(intent: HistoryIntent, wallet: WalletState): string {
  const display = intent.display ?? intent.interface ?? "An intent that the wallet cannot read";
  const multisig = multisigOf(intent, wallet);

  const named = namedText(display, wallet, [], inputAddresses(intent.inputs ?? {}));
  return multisig === undefined ? named : `${multisig}: ${named}`;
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
