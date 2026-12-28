// The Try it console of a Bunker request. The owner's wallet signs the text of the intent, so the
// run is three calls: `POST /v1/vector-wallets/prepare`, the wallet's `signMessage` with
// `POST /v1/vector-wallets/submit`, and the owner's transaction that carries the signed text.

import { useEffect, useRef, useState } from "react";
import { type Bunker, prepareText, sendOwnerTransaction, signText } from "@/bunker";
import {
  type BunkerAction,
  type BunkerCall,
  nextBunkerAction,
  preparedOf,
  signedOf,
  withOwnerPays,
} from "@/bunker-run";
import { BunkerActionCard, BunkerCallCard } from "@/components/BunkerCards";
import { ConsoleHead, timed, useMounted } from "@/components/Console";
import { Notice } from "@/components/Notice";
import { Quiet } from "@/components/Pending";
import { useConnectedWallet } from "@/queries";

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
  const run = useBunkerRun(props);
  const { calls, action, busy } = run;
  const plan = connected === null ? null : withOwnerPays(props.request, connected.account.address);
  const last = calls.at(-1);
  const finished = last?.kind === "send" && last.outcome.ok;
  const failed = last !== undefined && !last.outcome.ok;

  return (
    <div className="flex min-w-0 flex-col gap-md">
      <ConsoleHead
        title="Try it as a Bunker"
        onRunAll={action === null ? null : () => run.runAll().catch(() => undefined)}
        runAllDisabled={busy || !props.ready || connected === null}
        onReset={calls.length > 0 ? run.reset : null}
        busy={busy}
      />

      {connected === null && <Quiet>Connect a wallet to run this request as a Bunker.</Quiet>}
      {calls.map((call, index) => (
        <BunkerCallCard
          // biome-ignore lint/suspicious/noArrayIndexKey: a call's position in the run is its identity.
          key={index}
          number={index + 1}
          call={call}
          onRetry={index === calls.length - 1 && failed ? run.retry : undefined}
        />
      ))}
      {action !== null && plan !== null && (
        <BunkerActionCard
          number={calls.length + 1}
          action={action}
          plan={plan}
          wallet={props.bunker.address}
          calls={calls}
          busy={busy || !props.ready}
          onRun={() => run.perform(action).catch(() => undefined)}
        />
      )}
      {finished && <Notice tone="success">Done. The owner's text ran onchain.</Notice>}
    </div>
  );
}

/// The calls of one Bunker run, and the calls that it makes next.
function useBunkerRun(props: Props) {
  const connected = useConnectedWallet();
  const [calls, setCalls] = useState<BunkerCall[]>([]);
  const [busy, setBusy] = useState(false);
  const made = useRef<BunkerCall[]>([]);
  const mounted = useMounted();
  const plan = connected === null ? null : withOwnerPays(props.request, connected.account.address);
  const action = nextBunkerAction(calls);
  const finished = calls.at(-1)?.kind === "send" && calls.at(-1)?.outcome.ok === true;

  const keep = (next: BunkerCall[]) => {
    made.current = next;
    if (mounted.current) setCalls(next);
  };

  const perform = async (next: BunkerAction) => {
    if (connected === null || plan === null) return;

    setBusy(true);
    try {
      const call = await callFor(next, { ...props, connected, plan, calls: made.current });
      keep([...made.current, call]);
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

  return {
    calls,
    action,
    busy,
    perform,
    runAll,
    reset: () => keep([]),
    /// Drops the failed call, so its card asks for the same call again.
    retry: () => keep(made.current.slice(0, -1)),
  };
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
