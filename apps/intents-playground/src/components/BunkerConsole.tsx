// The Try it console of a Bunker request. The owner's wallet signs the text of the intent, so the
// run is three calls: `POST /v1/vector-wallets/prepare`, the wallet's `signMessage` with
// `POST /v1/vector-wallets/submit`, and the owner's transaction that carries the signed text.

import { useEffect, useRef, useState } from "react";
import {
  type Bunker,
  type PreparedText,
  prepareText,
  sendOwnerTransaction,
  signText,
} from "@/bunker";
import {
  type BunkerAction,
  type BunkerCall,
  nextBunkerAction,
  preparedOf,
  signedOf,
  withOwnerPays,
} from "@/bunker-run";
import { Snippets } from "@/components/Code";
import { Card, ErrorView, OutcomeHead, RunButton, timed } from "@/components/Console";
import { Estimates } from "@/components/Plan";
import { explorerUrl, shortAddress } from "@/known";
import { useConnectedWallet } from "@/queries";
import { prepareTextSnippets, submitTextSnippets } from "@/snippets";

interface Props {
  request: object;
  bunker: Bunker;
  ready: boolean;
  onSent: (signature: string) => void;
  /// Makes every call as soon as the console opens.
  autoRun?: boolean;
  /// Runs once, when the last call of the request lands.
  onFinished?: () => void;
}

export function BunkerConsole(props: Props) {
  const connected = useConnectedWallet();
  const [calls, setCalls] = useState<BunkerCall[]>([]);
  const [busy, setBusy] = useState(false);
  const made = useRef<BunkerCall[]>([]);
  const mounted = useRef(true);
  const plan = connected === null ? null : withOwnerPays(props.request, connected.account.address);
  const action = nextBunkerAction(calls);
  const finished = calls.at(-1)?.kind === "send" && calls.at(-1)?.outcome.ok === true;

  useEffect(() => {
    mounted.current = true;

    return () => {
      mounted.current = false;
    };
  }, []);

  const perform = async (next: BunkerAction) => {
    if (connected === null || plan === null) return;

    setBusy(true);
    try {
      const call = await callFor(next, { ...props, connected, plan, calls: made.current });
      made.current = [...made.current, call];
      if (mounted.current) setCalls(made.current);
    } finally {
      setBusy(false);
    }
  };

  const runAll = async () => {
    for (let next = nextBunkerAction(made.current); next !== null; ) {
      await perform(next);
      next = mounted.current ? nextBunkerAction(made.current) : null;
    }
  };

  const reported = useRef(false);
  const autoStarted = useRef(false);

  useEffect(() => {
    if (finished && !reported.current) {
      reported.current = true;
      props.onFinished?.();
    }

    if (props.autoRun === true && !autoStarted.current && connected !== null) {
      autoStarted.current = true;
      runAll().catch(() => undefined);
    }
  });

  const reset = () => {
    made.current = [];
    setCalls([]);
  };

  return (
    <div className="console">
      <div className="console-head">
        <div className="section-title">Try it as a Bunker</div>
        <div className="console-actions">
          {action !== null && (
            <button
              type="button"
              className="btn btn-sec-sm"
              disabled={busy || !props.ready || connected === null}
              onClick={() => runAll().catch(() => undefined)}
            >
              Run every call
            </button>
          )}
          {calls.length > 0 && (
            <button type="button" className="btn btn-sec-sm" disabled={busy} onClick={reset}>
              Start over
            </button>
          )}
        </div>
      </div>

      {calls.map((call, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a call's position in the run is its identity.
        <CallCard key={index} number={index + 1} call={call} />
      ))}
      {action !== null && plan !== null && (
        <ActionCard
          number={calls.length + 1}
          action={action}
          plan={plan}
          wallet={props.bunker.address}
          calls={calls}
          busy={busy || !props.ready}
          onRun={() => perform(action).catch(() => undefined)}
        />
      )}
      {finished && <div className="callout callout-green">Done. The owner's text ran onchain.</div>}
    </div>
  );
}

interface CallContext extends Props {
  connected: NonNullable<ReturnType<typeof useConnectedWallet>>;
  plan: object;
  calls: readonly BunkerCall[];
}

async function callFor(action: BunkerAction, context: CallContext): Promise<BunkerCall> {
  switch (action) {
    case "prepare": {
      const outcome = await timed(() =>
        prepareText(context.connected, context.bunker, context.plan)
      );

      return { kind: "prepare", plan: context.plan, outcome };
    }
    case "sign": {
      const prepared = preparedOf(context.calls);
      if (prepared === null) throw new Error("No prepared text to sign.");

      return { kind: "sign", outcome: await timed(() => signText(context.connected, prepared)) };
    }
    case "send": {
      const signed = signedOf(context.calls);
      if (signed === null) throw new Error("No signed text to send.");

      const outcome = await timed(async () => {
        const signature = await sendOwnerTransaction(context.connected, signed.messageBytes);
        context.onSent(signature);

        return { signature };
      });

      return { kind: "send", outcome };
    }
    default:
      return action satisfies never;
  }
}

function ActionCard(props: {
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
        <Card
          number={number}
          title="signMessage, then POST /v1/vector-wallets/submit"
          host="your wallet"
        >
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
          <div className="section-sub">
            The service built the transaction that runs the signed text. Your wallet pays its fee.
          </div>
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
    <div className="bunker-signs">
      <div className="bunker-signs-head">
        <span className="check-line check-good">
          ✓ The browser checked this text against the chain.
        </span>
        <span className="section-sub">
          {bytes} bytes of UTF-8, signed by {shortAddress(prepared.signer)}. The Vector wallet runs
          nothing else.
        </span>
      </div>
      <pre className="bunker-text">{reviewed.text}</pre>
      <Estimates chained={prepared.chained ?? []} />
    </div>
  );
}

function CallCard({ number, call }: { number: number; call: BunkerCall }) {
  switch (call.kind) {
    case "prepare":
      return (
        <Card number={number} title="POST /v1/vector-wallets/prepare" host="intents service">
          <OutcomeHead outcome={call.outcome} okLabel="Prepared and reviewed" />
          {call.outcome.ok ? (
            <SignedTextView prepared={call.outcome.value} />
          ) : (
            <ErrorView error={call.outcome.error} />
          )}
        </Card>
      );
    case "sign":
      return (
        <Card
          number={number}
          title="signMessage, then POST /v1/vector-wallets/submit"
          host="your wallet"
        >
          <OutcomeHead outcome={call.outcome} okLabel="Signed" />
          {call.outcome.ok ? (
            <div className="data-rows">
              <div className="data-row">
                <span className="dr-label">
                  Signature{call.outcome.value.envelope === null ? "" : ", in an off-chain message"}
                </span>
                <span className="dr-value long-value">
                  <code>{call.outcome.value.signature}</code>
                </span>
              </div>
            </div>
          ) : (
            <ErrorView error={call.outcome.error} />
          )}
        </Card>
      );
    case "send":
      return (
        <Card number={number} title="sendTransaction" host="your wallet">
          <OutcomeHead outcome={call.outcome} okLabel="Landed" />
          {call.outcome.ok ? (
            <a
              href={explorerUrl("tx", call.outcome.value.signature)}
              target="_blank"
              rel="noreferrer"
            >
              {shortAddress(call.outcome.value.signature)} ↗
            </a>
          ) : (
            <ErrorView error={call.outcome.error} />
          )}
        </Card>
      );
    default:
      return call satisfies never;
  }
}
