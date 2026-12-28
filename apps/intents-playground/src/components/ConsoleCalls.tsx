// The card of each call that a Try it console made, with its answer.

import type { Answer, SignStep } from "@intents/client/service";
import { Badge } from "@solana/ui/badge";
import { List } from "@solana/ui/list";
import type { Wallet } from "@/api";
import { Card, ErrorView, OutcomeHead } from "@/components/CallCard";
import { Snippets } from "@/components/Code";
import type { Run } from "@/components/Console";
import { JsonView } from "@/components/JsonView";
import { ExplorerLink } from "@/components/Plan";
import { type Check, SignView } from "@/components/SignView";
import { shortAddress } from "@/known";
import { nameOf } from "@/names";
import { useListEntries } from "@/queries";
import type { Call, Landed, Outcome } from "@/run";
import { buildSnippet, continueSnippet, sendSnippets, startSnippets } from "@/snippets";

export function CallCard(props: {
  number: number;
  call: Call;
  run: Run;
  wallets: Wallet[];
  onRetry: (() => void) | undefined;
}) {
  const { number, call } = props;

  switch (call.kind) {
    case "service":
      return (
        <Card number={number} title={serviceTitle(call.route)} host="intents service">
          <Snippets
            snippets={
              call.route === "start"
                ? startSnippets(call.body)
                : { curl: continueSnippet(call.body) }
            }
          />
          <ServiceResult outcome={call.outcome} onRetry={props.onRetry} />
        </Card>
      );
    case "build":
      return (
        <Card number={number} title="POST /shielded/build" host="your wallet">
          <Snippets snippets={{ curl: buildSnippet(call.spend, call.prover) }} />
          <OutcomeHead outcome={call.outcome} okLabel="Built and proved" />
          {call.outcome.ok ? (
            <JsonView value={call.outcome.value} />
          ) : (
            <ErrorView error={call.outcome.error} onRetry={props.onRetry} />
          )}
        </Card>
      );
    case "send":
      return (
        <Card number={number} title="POST /send" host="your wallet">
          <SendBody step={call.step} run={props.run} wallets={props.wallets} />
          <SendResult outcome={call.outcome} wallets={props.wallets} onRetry={props.onRetry} />
        </Card>
      );
  }
}

/// What a send shows: the browser's verification of the step, and the step's message.
export function SendBody(props: { step: SignStep; run: Run; wallets: Wallet[] }) {
  const { step } = props;
  const compiled = step.transaction?.messageBytes ?? "";

  return (
    <>
      <SignView step={step} check={checkOf(props.run, step)} wallets={props.wallets} />
      <Snippets snippets={sendSnippets(compiled)} />
    </>
  );
}

export function serviceTitle(route: "start" | "continue"): string {
  return route === "start" ? "POST /v1/intents" : "POST /v1/intents/continue";
}

export function checkOf(run: Run, step: SignStep): Check | undefined {
  return step.transaction === undefined ? undefined : run.checks[step.transaction.messageBytes];
}

function ServiceResult(props: { outcome: Outcome<Answer>; onRetry: (() => void) | undefined }) {
  const { outcome } = props;

  if (!outcome.ok) {
    return (
      <>
        <OutcomeHead outcome={outcome} okLabel="" />
        <ErrorView error={outcome.error} onRetry={props.onRetry} />
      </>
    );
  }

  return (
    <>
      <div className="flex flex-wrap items-center gap-xs">
        <Badge tone="success">200</Badge>
        <span className="type-body-sm text-subtle">
          next: <b className="text-strong">{outcome.value.next.kind}</b>
        </span>
        <span className="ms-auto type-body-xs text-subtle">{outcome.ms} ms</span>
      </div>
      {outcome.value.transactions.map((transaction) => (
        <p
          className="flex items-center gap-2xs type-body-sm text-subtle"
          key={`${transaction.step}:${transaction.signature}`}
        >
          Step {transaction.step}: {shortAddress(transaction.signature)}
          <ExplorerLink kind="tx" value={transaction.signature} />
        </p>
      ))}
      <JsonView value={outcome.value} />
    </>
  );
}

export function SendResult(props: {
  outcome: Outcome<Landed>;
  wallets: Wallet[];
  onRetry?: (() => void) | undefined;
}) {
  const { outcome, wallets } = props;
  const entries = useListEntries();

  if (!outcome.ok) {
    return (
      <>
        <OutcomeHead outcome={outcome} okLabel="" />
        <ErrorView error={outcome.error} onRetry={props.onRetry} />
      </>
    );
  }

  const { signature, changes } = outcome.value;
  const shown = changes.filter(
    (change) => change.asset !== "SOL" || nameOf(change.owner, wallets, entries) !== null
  );

  return (
    <>
      <div className="flex flex-wrap items-center gap-xs">
        <Badge tone="success">Landed</Badge>
        <span className="flex items-center gap-2xs type-body-sm text-strong">
          {shortAddress(signature)}
          <ExplorerLink kind="tx" value={signature} />
        </span>
        <span className="ms-auto type-body-xs text-subtle">{outcome.ms} ms</span>
      </div>
      {shown.length > 0 && (
        <List.Root aria-label="Balance changes">
          {shown.map((change) => (
            <List.Item key={`${change.owner} ${change.asset}`}>
              <List.Content>
                <List.Label title={change.owner}>
                  {nameOf(change.owner, wallets, entries) ?? shortAddress(change.owner)}
                </List.Label>
              </List.Content>
              <List.End>
                <List.Value
                  className={change.delta.startsWith("-") ? "text-danger" : "text-success"}
                >
                  {change.delta}{" "}
                  {nameOf(change.asset, [], entries) ??
                    (change.asset.length > 12 ? shortAddress(change.asset) : change.asset)}
                </List.Value>
              </List.End>
            </List.Item>
          ))}
        </List.Root>
      )}
    </>
  );
}
