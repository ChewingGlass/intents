// The cards of a Bunker run: the call that it makes next, and each call that it made.

import { Badge } from "@solana/ui/badge";
import type { PreparedText } from "@/bunker";
import type { BunkerAction, BunkerCall } from "@/bunker-run";
import { preparedOf } from "@/bunker-run";
import { Card, ErrorView, OutcomeHead, RunButton } from "@/components/CallCard";
import { CODE_BOX, Snippets } from "@/components/Code";
import { Quiet } from "@/components/Pending";
import { Estimates, ExplorerLink, Row, Rows } from "@/components/Plan";
import { shortAddress } from "@/known";
import { prepareTextSnippets, submitTextSnippets } from "@/snippets";

const SIGN_TITLE = "signMessage, then POST /v1/vector-wallets/submit";

export function BunkerActionCard(props: {
  number: number;
  action: BunkerAction;
  plan: object;
  wallet: string;
  calls: readonly BunkerCall[];
  busy: boolean;
  onRun: () => void;
}) {
  const { number, action } = props;
  const prepared = preparedOf(props.calls);

  switch (action) {
    case "prepare":
      return (
        <Card number={number} title="POST /v1/vector-wallets/prepare" host="intents service">
          <Snippets snippets={prepareTextSnippets(props.wallet, props.plan)} />
          <RunButton label="Prepare the text" disabled={props.busy} onClick={props.onRun} />
        </Card>
      );
    case "sign":
      return (
        <Card number={number} title={SIGN_TITLE} host="your wallet">
          {prepared !== null && <SignedTextView prepared={prepared} />}
          <Snippets snippets={submitTextSnippets(prepared?.prepared.preview ?? "")} />
          <RunButton
            label="Sign the text in your wallet"
            disabled={props.busy}
            onClick={props.onRun}
          />
        </Card>
      );
    case "send":
      return (
        <Card number={number} title="sendTransaction" host="your wallet">
          <Quiet>
            The service built the transaction that runs the signed text. Your wallet pays its fee.
          </Quiet>
          <RunButton label="Sign and send" disabled={props.busy} onClick={props.onRun} />
        </Card>
      );
    default:
      return action satisfies never;
  }
}

/// The text as the owner's wallet shows it, byte for byte, after the browser's review of it.
function SignedTextView({ prepared: { prepared, reviewed } }: { prepared: PreparedText }) {
  const bytes = new TextEncoder().encode(reviewed.text).length;

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <div className="flex flex-wrap items-center gap-xs">
        <Badge tone="success">Checked</Badge>
        <span className="type-body-sm text-strong">
          The browser checked this text against the chain.
        </span>
      </div>
      <Quiet>
        {bytes} bytes of UTF-8, signed by {shortAddress(prepared.signer)}. The Vector wallet runs
        nothing else.
      </Quiet>
      <pre className={`${CODE_BOX} whitespace-pre-wrap wrap-anywhere`}>{reviewed.text}</pre>
      <Estimates chained={prepared.chained ?? []} />
    </div>
  );
}

export function BunkerCallCard(props: {
  number: number;
  call: BunkerCall;
  onRetry: (() => void) | undefined;
}) {
  const { number, call, onRetry } = props;

  switch (call.kind) {
    case "prepare":
      return (
        <Card number={number} title="POST /v1/vector-wallets/prepare" host="intents service">
          <OutcomeHead outcome={call.outcome} okLabel="Prepared and reviewed" />
          {call.outcome.ok ? (
            <SignedTextView prepared={call.outcome.value} />
          ) : (
            <ErrorView error={call.outcome.error} onRetry={onRetry} />
          )}
        </Card>
      );
    case "sign":
      return (
        <Card number={number} title={SIGN_TITLE} host="your wallet">
          <OutcomeHead outcome={call.outcome} okLabel="Signed" />
          {call.outcome.ok ? (
            <Rows label="Signature">
              <Row
                label={`Signature${call.outcome.value.envelope === null ? "" : ", in an off-chain message"}`}
                value={<code className="type-mono-xs">{call.outcome.value.signature}</code>}
              />
            </Rows>
          ) : (
            <ErrorView error={call.outcome.error} onRetry={onRetry} />
          )}
        </Card>
      );
    case "send":
      return (
        <Card number={number} title="sendTransaction" host="your wallet">
          <OutcomeHead outcome={call.outcome} okLabel="Landed" />
          {call.outcome.ok ? (
            <p className="flex items-center gap-2xs type-body-sm text-strong">
              {shortAddress(call.outcome.value.signature)}
              <ExplorerLink kind="tx" value={call.outcome.value.signature} />
            </p>
          ) : (
            <ErrorView error={call.outcome.error} onRetry={onRetry} />
          )}
        </Card>
      );
    default:
      return call satisfies never;
  }
}
