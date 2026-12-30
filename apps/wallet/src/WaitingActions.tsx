// What waits for a delay: each action that the guard holds a schedule of, and the change of the scope
// that waits for the scope's loosening delay. The chain says what waits, when, and what each
// scheduled action does, so every device shows the same list.

import type { IntentRequest } from "@intents/command/fill/prepare";
import { displayTitle } from "@intents/command/model/display-words";
import { SOL_DECIMALS } from "@intents/command/model/holdings";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import type { Landed, WalletState } from "@/data";
import { timeText } from "@/devnet/delayed-plan";
import { useGuardSchedule } from "@/devnet/guard-schedule";
import { useScheduledActions } from "@/devnet/scheduled-actions";
import { readScope, type ScopeView, scopeKey } from "@/devnet/scope";
import {
  changeWindow,
  type PendingChange,
  pendingChangeKey,
  readinessAt,
  readPendingChange,
  waitingChangeOf,
} from "@/devnet/scope-change";
import { landScopeAction, planScopeAction } from "@/devnet/scope-edit";
import { useSession } from "@/devnet/session-context";
import { useChainNowMs } from "@/devnet/use-chain-now";
import { actionDisplay } from "@/model/action-display";
import {
  type GuardSchedule,
  type ScheduledAction,
  type WaitingRow,
  waitingRows,
} from "@/model/guard-schedule";
import { namedText } from "@/names";
import { TextReview } from "@/TextReview";
import { SOL_MINT } from "@/tokens";

/// The text that a row's button reviews: what it signs, and the title of the landed action.
interface Review {
  key: string;
  intents: readonly IntentRequest[];
  landed: string;
}

const CANCEL_SCHEDULE = "solana.org/guard.cancelSchedule";

/// The `guard.cancelSchedule` intent that frees the slot of `digest`. The scope authority signs it.
const cancelIntent = (vault: string, scope: string, digest: string): IntentRequest => ({
  interface: `${CANCEL_SCHEDULE}@^1`,
  implementation: "solana.org/intents.guard.cancelSchedule@^1",
  inputs: { authority: vault, scope, wallet: vault, digest },
});

const cancelChangeIntent = (vault: string, scope: string): IntentRequest => ({
  interface: "solana.org/scope.cancelChange@^1",
  implementation: "solana.org/intents.scope.cancelChange@^1",
  inputs: { authority: vault, scope },
});

/// Why this bunker cannot cancel a schedule, or `null` when it can.
function cancelBlocked(
  wallet: WalletState,
  schedule: GuardSchedule,
  own: ScopeView
): string | null {
  if (schedule.scope !== own.address || own.authority !== wallet.vault)
    return "Only the authority of the scope that governs this bunker can cancel it.";

  return wallet.offered?.definitions.has(CANCEL_SCHEDULE) === true
    ? null
    : "This registry does not publish guard.cancelSchedule yet, so a wait cannot be cancelled here. A schedule ends on its own 30 days after it starts.";
}

/// The action in words: the display of its interface with its inputs, or its interface's id when the
/// page does not offer the interface.
function displayOf(action: ScheduledAction, wallet: WalletState): string {
  const definition = wallet.offered?.definitions.get(action.intent.interface.split("@")[0] ?? "");
  const decimalsOf = (mint: string) =>
    mint === SOL_MINT
      ? SOL_DECIMALS
      : wallet.holdings.find((holding) => holding.mint === mint)?.decimals;

  return definition === undefined
    ? action.intent.interface
    : displayTitle([actionDisplay(definition, action.intent.inputs, decimalsOf)]);
}

function rowText(row: WaitingRow, wallet: WalletState): { title: string; detail: string } {
  switch (row.kind) {
    case "known":
      return {
        title: displayOf(row.action, wallet),
        detail: row.ready
          ? `Ready. It can run until ${timeText(row.slot.expiresAt)}.`
          : `Ready at ${timeText(row.readyAt)}. It can run until ${timeText(row.slot.expiresAt)}.`,
      };
    case "unknown":
      return {
        title: "An action scheduled elsewhere",
        detail: `${
          row.ready.kind === "at"
            ? `Ready at ${timeText(row.ready.readyAt)}.`
            : `Ready between ${timeText(row.ready.first)} and ${timeText(row.ready.last)}, by the delay of its action.`
        } It can run until ${timeText(row.slot.expiresAt)}. The page found no transaction that states it, so to run it, type the same action again.`,
      };
    case "expired":
      return {
        title: displayOf(row.action, wallet),
        detail: `Its schedule ended at ${timeText(row.slot.expiresAt)} before it ran. Schedule it again to start a new wait.`,
      };
    default:
      return row satisfies never;
  }
}

const rowKey = (row: WaitingRow) => row.slot.digest;

/// The chain's reads that the list joins: the guard's schedules and the own scope's waiting change.
function useWaitingReads() {
  const session = useSession();
  const { vault } = session.wallet;
  const ownAddress = session.wallet.scope.address;
  const schedule = useGuardSchedule(ownAddress, vault).data ?? null;
  const own = useQuery({
    queryKey: scopeKey(ownAddress),
    queryFn: () => readScope(ownAddress),
  }).data;
  const delayed = own !== undefined && own.loosenDelayHours > 0;
  const pending = useQuery({
    queryKey: pendingChangeKey(ownAddress),
    queryFn: () => readPendingChange(ownAddress),
    enabled: delayed,
  }).data;

  return { vault, schedule, own, pending: delayed ? (pending ?? null) : null };
}

export function WaitingActions(props: { wallet: WalletState; onLanded: (landed: Landed) => void }) {
  const { vault, schedule, own, pending } = useWaitingReads();
  const now = Math.floor((useChainNowMs(schedule !== null) ?? Date.now()) / 1000);
  const [review, setReview] = useState<Review | null>(null);
  const actions = useScheduledActions(schedule, vault).data ?? new Map<string, ScheduledAction>();
  const rows = schedule === null ? [] : waitingRows(schedule, actions, now);
  if (rows.length === 0 && pending === null) return null;

  const blocked =
    schedule === null || own === undefined ? null : cancelBlocked(props.wallet, schedule, own);
  const context: RowContext = {
    vault,
    scope: schedule?.scope ?? "",
    blocked,
    onReview: setReview,
    displayOf: (action) => displayOf(action, props.wallet),
  };
  const reviewed = (key: string) =>
    review?.key === key ? (
      <WaitingReview review={review} onLanded={props.onLanded} onDone={() => setReview(null)} />
    ) : null;

  return (
    <section className="flex flex-col gap-xs" aria-label="Waiting">
      <h2 className="type-heading-xs text-strong">Waiting</h2>
      <List.Root aria-label="Waiting">
        {own !== undefined && pending !== null && (
          <ScopeChangeRow
            own={own}
            pending={pending}
            context={context}
            review={reviewed(CHANGE_KEY)}
          />
        )}
        {rows.map((row) => (
          <RowItem
            key={rowKey(row)}
            row={row}
            wallet={props.wallet}
            buttons={rowButtons(row, context)}
            review={reviewed(rowKey(row))}
          />
        ))}
      </List.Root>
      {blocked !== null && rows.some((row) => row.kind !== "expired") && (
        <p className="type-body-xs text-subtle">{blocked}</p>
      )}
    </section>
  );
}

function RowItem(props: {
  row: WaitingRow;
  wallet: WalletState;
  buttons: ReactNode;
  review: ReactNode;
}) {
  const { title, detail } = rowText(props.row, props.wallet);

  return (
    <List.Item>
      <List.Content>
        <List.Title className="wrap-anywhere">{namedText(title, props.wallet)}</List.Title>
        <List.Description className="wrap-anywhere max-md:whitespace-normal">
          {detail}
        </List.Description>
        {props.review}
      </List.Content>
      <List.Actions>{props.buttons}</List.Actions>
    </List.Item>
  );
}

interface RowContext {
  vault: string;
  scope: string;
  blocked: string | null;
  onReview: (review: Review) => void;
  displayOf: (action: ScheduledAction) => string;
}

function rowButtons(row: WaitingRow, context: RowContext): ReactNode {
  const key = rowKey(row);
  if (row.kind === "expired")
    return (
      <Button
        size="sm"
        onClick={() =>
          context.onReview({
            key,
            intents: [row.action.intent],
            landed: `Waiting: ${context.displayOf(row.action)}`,
          })
        }
      >
        Schedule again
      </Button>
    );

  const cancel = {
    key,
    intents: [cancelIntent(context.vault, context.scope, row.slot.digest)],
    landed: "Cancelled a waiting action",
  };

  return (
    <div className="flex gap-2xs">
      {row.kind === "known" && row.ready && (
        <Button
          size="sm"
          onClick={() =>
            context.onReview({
              key,
              intents: [row.action.intent],
              landed: context.displayOf(row.action),
            })
          }
        >
          Run
        </Button>
      )}
      <Button
        size="sm"
        variant="secondary"
        disabled={context.blocked !== null}
        title={context.blocked ?? undefined}
        onClick={() => context.onReview(cancel)}
      >
        Cancel
      </Button>
    </div>
  );
}

const CHANGE_KEY = "scope-change";

/// The change of the own scope that waits for its loosening delay, as a row of the same list.
function ScopeChangeRow(props: {
  own: ScopeView;
  pending: PendingChange;
  context: RowContext;
  review: ReactNode;
}) {
  const { own, context } = props;
  const window = changeWindow(props.pending, own.loosenDelayHours);
  const readiness = readinessAt(window, Date.now() / 1000);
  const waiting = waitingChangeOf(own.address, props.pending);
  const detail = {
    waiting: `Ready at ${timeText(window.readyAt)}. It can finish until ${timeText(window.expiresAt)}.`,
    ready: `Ready. It can finish until ${timeText(window.expiresAt)}.`,
    expired: `It expired at ${timeText(window.expiresAt)}. Make the change again to start a new delay.`,
  }[readiness];
  const cancel = {
    key: CHANGE_KEY,
    intents: [cancelChangeIntent(context.vault, own.address)],
    landed: "Cancelled the waiting change",
  };

  return (
    <List.Item>
      <List.Content>
        <List.Title className="wrap-anywhere">
          {waiting?.display ?? "A change of this bunker's scope"}
        </List.Title>
        <List.Description className="wrap-anywhere max-md:whitespace-normal">
          {detail} The scope's loosening delay holds it.
        </List.Description>
        {props.review}
      </List.Content>
      <List.Actions>
        <div className="flex gap-2xs">
          {waiting !== null && readiness === "ready" && (
            <Button
              size="sm"
              onClick={() =>
                context.onReview({
                  key: CHANGE_KEY,
                  intents: waiting.intents,
                  landed: waiting.display,
                })
              }
            >
              Finish
            </Button>
          )}
          <Button size="sm" variant="secondary" onClick={() => context.onReview(cancel)}>
            Cancel
          </Button>
        </div>
      </List.Actions>
    </List.Item>
  );
}

function WaitingReview(props: {
  review: Review;
  onLanded: (landed: Landed) => void;
  onDone: () => void;
}) {
  const session = useSession();
  const queryClient = useQueryClient();

  return (
    <TextReview
      queryKey={["waiting-review", session.wallet.address, JSON.stringify(props.review)]}
      plan={async () => ({
        planned: await planScopeAction(session, { intents: props.review.intents }),
        lead: "You sign this message.",
        landed: props.review.landed,
      })}
      land={(planned) => landScopeAction(session, planned)}
      refusedLead="This cannot run: "
      failedLead="This failed: "
      onCancel={props.onDone}
      onLanded={(landed) => {
        props.onLanded(landed);
        void queryClient.invalidateQueries({
          queryKey: pendingChangeKey(session.wallet.scope.address),
        });
        void queryClient.invalidateQueries({ queryKey: scopeKey(session.wallet.scope.address) });
        props.onDone();
      }}
    />
  );
}
