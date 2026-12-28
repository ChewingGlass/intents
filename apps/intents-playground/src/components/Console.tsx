// The Try it console: each HTTP call of a request as a numbered card, with its code and its answer.
// A request of one transaction is two calls: `POST /v1/intents`, then the wallet's `POST /send`.

import { type Answer, type Recipe, ServiceError, type SignStep } from "@intents/client/service";
import { Button } from "@solana/ui/button";
import { Steps } from "@solana/ui/steps";
import { useEffect, useRef, useState } from "react";
import { api, type Prover, type Wallet } from "@/api";
import { ActionCard } from "@/components/ConsoleActions";
import { CallCard } from "@/components/ConsoleCalls";
import { Notice } from "@/components/Notice";
import type { Check } from "@/components/SignView";
import { errorMessage } from "@/errors";
import { balanceChanges } from "@/landed";
import { keepRendered } from "@/rendered";
import {
  type Action,
  type Call,
  type CallError,
  type Landed,
  latestAnswer,
  nextAction,
  type Outcome,
  signed,
} from "@/run";
import { reviewStep, signAndSendStep } from "@/signing";

export interface ConsoleProps {
  request: object;
  recipe: Recipe | null;
  tamper: boolean;
  ready: boolean;
  wallets: Wallet[];
  onSent: (signature: string) => void;
  /// Makes every call as soon as the console opens.
  autoRun?: boolean;
  /// Runs once, when the last call of the request lands.
  onFinished?: () => void;
}

export function Console(props: ConsoleProps) {
  const run = useRun(props);
  const { calls, action } = run;
  const latest = latestAnswer(calls);
  const first = calls[0];
  const warnings =
    first?.kind === "service" && first.outcome.ok ? first.outcome.value.warnings : [];
  const last = calls.at(-1);
  const failed = last !== undefined && !last.outcome.ok;
  const finished = latest !== null && action === null && !failed;
  const reported = useRef(false);
  const requestText = JSON.stringify(props.request);
  const answer = latest?.answer ?? null;

  useEffect(() => {
    if (answer !== null) keepRendered(requestText, answer);
  }, [answer, requestText]);

  useEffect(() => {
    if (finished && !reported.current) {
      reported.current = true;
      props.onFinished?.();
    }
  });

  return (
    <div className="flex min-w-0 flex-col gap-md">
      <ConsoleHead
        title="Try it"
        onRunAll={action !== null && action.kind !== "compile" ? run.runAll : null}
        runAllDisabled={run.busy || !props.ready}
        onReset={calls.length > 0 ? run.reset : null}
        busy={run.busy}
      />

      {(warnings ?? []).map((warning) => (
        <Notice key={warning} tone="warning">
          {warning}
        </Notice>
      ))}
      {latest !== null && latest.answer.steps.length > 1 && (
        <StepsBar steps={latest.answer.steps} finished={finished} />
      )}

      {calls.map((call, index) => (
        <CallCard
          // biome-ignore lint/suspicious/noArrayIndexKey: a call's position in the run is its identity.
          key={index}
          number={index + 1}
          call={call}
          run={run}
          wallets={props.wallets}
          onRetry={index === calls.length - 1 && failed ? run.retry : undefined}
        />
      ))}
      {action !== null && (
        <ActionCard number={calls.length + 1} action={action} run={run} props={props} />
      )}
      {finished && latest.answer.next.kind === "done" && (
        <Notice tone="success">Done. {latest.answer.next.message}.</Notice>
      )}
    </div>
  );
}

/// The console's title, with the buttons that run every call and that start over.
export function ConsoleHead(props: {
  title: string;
  onRunAll: (() => void) | null;
  runAllDisabled: boolean;
  onReset: (() => void) | null;
  busy: boolean;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-xs">
      <h2 className="type-heading-xs text-strong">{props.title}</h2>
      <div className="flex flex-wrap gap-xs">
        {props.onRunAll !== null && (
          <Button
            size="sm"
            variant="secondary"
            disabled={props.runAllDisabled}
            onClick={props.onRunAll}
          >
            Run every call
          </Button>
        )}
        {props.onReset !== null && (
          <Button size="sm" variant="secondary" disabled={props.busy} onClick={props.onReset}>
            Start over
          </Button>
        )}
      </div>
    </div>
  );
}

export type Run = ReturnType<typeof useRun>;

/// The calls of one run. The parent keys the console by its request, so a new request starts a new
/// run.
function useRun(props: ConsoleProps) {
  const [calls, setCalls] = useState<Call[]>([]);
  const [busy, setBusy] = useState(false);
  const [prover, setProver] = useState<Prover>("wallet");
  const { checks, verify, clearChecks } = useChecks();
  const made = useRef<Call[]>([]);
  const mounted = useMounted();
  const action = nextAction(calls);

  const pending = action?.kind === "send" ? action.step : null;
  const pendingKey = pending?.transaction?.messageBytes ?? null;

  // A step to sign is verified as soon as it arrives, so its card shows the result.
  useEffect(() => {
    if (pending !== null && pendingKey !== null && checks[pendingKey] === undefined) {
      verify(pending, props.request, signed(made.current)).catch(() => undefined);
    }
  });

  const keep = (next: Call[]) => {
    made.current = next;
    if (mounted.current) setCalls(next);
  };

  const perform = async (next: Action): Promise<Call> => {
    setBusy(true);
    try {
      const call = await callFor(next, { ...props, prover, signed: signed(made.current) });
      keep([...made.current, call]);

      return call;
    } finally {
      setBusy(false);
    }
  };

  const runAll = async () => {
    for (
      let next = nextAction(made.current);
      next !== null && next.kind !== "compile" && mounted.current;
      next = nextAction(made.current)
    ) {
      if (next.kind === "continue" && next.checkAfter !== null) {
        await sleepUntil(next.checkAfter);
      }

      await perform(next);
    }
  };

  const reset = () => {
    keep([]);
    clearChecks();
  };

  useAutoRun(props.autoRun === true, runAll);

  return {
    calls,
    action,
    busy,
    checks,
    prover,
    setProver,
    perform,
    runAll,
    reset,
    /// Drops the failed call, so its card asks for the same call again.
    retry: () => keep(made.current.slice(0, -1)),
  };
}

export function useMounted() {
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;

    return () => {
      mounted.current = false;
    };
  }, []);

  return mounted;
}

function useAutoRun(enabled: boolean, runAll: () => Promise<void>) {
  const autoStarted = useRef(false);

  useEffect(() => {
    if (enabled && !autoStarted.current) {
      autoStarted.current = true;
      runAll().catch(() => undefined);
    }
  });
}

/// The browser's verification of each step to sign.
function useChecks() {
  const [checks, setChecks] = useState<Record<string, Check>>({});

  const verify = async (step: SignStep, request: object, alreadySigned: boolean) => {
    const transaction = step.transaction;

    if (transaction === undefined) throw new Error("the step holds no transaction");

    const key = transaction.messageBytes;
    setChecks((all) => ({ ...all, [key]: { state: "checking" } }));
    try {
      const review = await reviewStep(step, request, alreadySigned);
      setChecks((all) => ({ ...all, [key]: { state: "done", review } }));
    } catch (error) {
      setChecks((all) => ({ ...all, [key]: { state: "failed", message: errorMessage(error) } }));
      throw error;
    }
  };

  return { checks, verify, clearChecks: () => setChecks({}) };
}

interface CallContext extends ConsoleProps {
  prover: Prover;
  signed: boolean;
}

async function callFor(action: Action, context: CallContext): Promise<Call> {
  switch (action.kind) {
    case "start": {
      const outcome = await timed(() => api.start(context.request, context.tamper));

      return { kind: "service", route: "start", body: context.request, outcome };
    }
    case "continue": {
      const { body } = action;
      const outcome = await timed(() => api.resume(body));
      if (outcome.ok) {
        for (const transaction of outcome.value.transactions) context.onSent(transaction.signature);
      }

      return { kind: "service", route: "continue", body, outcome };
    }
    case "build": {
      const { step, spend } = action;
      const outcome = await timed(() => api.build(spend, context.prover));

      return { kind: "build", step, spend, prover: context.prover, outcome };
    }
    case "send": {
      const outcome = await timed(async () => {
        const { signature } = await signAndSendStep(action.step, context.request, context.signed);
        context.onSent(signature);

        return { signature, changes: await balanceChanges(signature) } satisfies Landed;
      });

      return { kind: "send", step: action.step, outcome };
    }
    case "compile":
      throw new Error("the caller compiles the instructions itself");
  }
}

export async function timed<T>(run: () => Promise<T>): Promise<Outcome<T>> {
  const started = performance.now();
  const ms = () => Math.round(performance.now() - started);

  try {
    const value = await run();

    return { ok: true, value, ms: ms() };
  } catch (error) {
    return { ok: false, error: callError(error), ms: ms() };
  }
}

function callError(error: unknown): CallError {
  if (error instanceof ServiceError) {
    return {
      status: error.status,
      code: error.code,
      message: error.message,
      logs: logsOf(error.details),
    };
  }

  return { status: null, code: "error", message: errorMessage(error), logs: [] };
}

function logsOf(details: unknown): string[] {
  const logs =
    typeof details === "object" && details !== null && "logs" in details ? details.logs : [];

  return Array.isArray(logs) ? logs.filter((log): log is string => typeof log === "string") : [];
}

function sleepUntil(time: string): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, Math.max(0, Date.parse(time) - Date.now())));
}

/// The request's steps as a wizard: done, current, and pending. Once the last step lands, every
/// step is done.
function StepsBar({ steps, finished }: { steps: Answer["steps"]; finished: boolean }) {
  const current = steps.findIndex((step) => step.state !== "done");

  return (
    <Steps.Root value={finished || current === -1 ? steps.length : current} aria-label="Steps">
      <Steps.List>
        {steps.map((step) => (
          <Steps.Item key={step.name}>
            <Steps.Indicator />
            <Steps.Title>{step.name}</Steps.Title>
          </Steps.Item>
        ))}
      </Steps.List>
    </Steps.Root>
  );
}
