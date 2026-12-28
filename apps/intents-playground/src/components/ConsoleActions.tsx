// The card of the call that a Try it console makes next, with the button that makes it.

import type { SignStep } from "@intents/client/service";
import type { Prover } from "@/api";
import { Card, RunButton } from "@/components/CallCard";
import { ChoiceSelect } from "@/components/ChoiceSelect";
import { Snippets } from "@/components/Code";
import type { ConsoleProps, Run } from "@/components/Console";
import { checkOf, SendBody } from "@/components/ConsoleCalls";
import { Quiet } from "@/components/Pending";
import type { Action } from "@/run";
import { latestAnswer } from "@/run";
import { buildSnippet, compileSnippets, continueSnippet, startSnippets } from "@/snippets";

const PROVERS: { label: string; value: Prover }[] = [
  { label: "in the wallet", value: "wallet" },
  { label: "on the service, which then sees the spend", value: "service" },
];

export function ActionCard(props: {
  number: number;
  action: Action;
  run: Run;
  props: ConsoleProps;
}) {
  const { number, action, run } = props;
  const perform = () => {
    run.perform(action).catch(() => undefined);
  };

  switch (action.kind) {
    case "start":
      return (
        <Card number={number} title="POST /v1/intents" host="intents service">
          <Snippets snippets={startSnippets(props.props.request)} />
          <RunButton
            label={run.busy ? "Sending…" : "Send request"}
            disabled={run.busy || !props.props.ready}
            onClick={perform}
          />
        </Card>
      );
    case "continue":
      return <ContinueCard number={number} action={action} run={run} onRun={perform} />;
    case "build":
      return <BuildCard number={number} action={action} run={run} onRun={perform} />;
    case "send":
      return <SendCard number={number} step={action.step} run={run} props={props.props} />;
    case "compile":
      return (
        <Card number={number} title="Compile, verify, and send" host="your code">
          <Quiet>The plan holds the instructions alone.</Quiet>
          <Snippets snippets={compileSnippets()} />
        </Card>
      );
  }
}

function SendCard(props: { number: number; step: SignStep; run: Run; props: ConsoleProps }) {
  const { step, run } = props;
  const check = checkOf(run, step);
  const verified = check?.state === "done" ? check.review.verified : null;
  const proves = verified?.matches === true && verified.intents.length > 0;

  return (
    <Card number={props.number} title="POST /send" host="your wallet">
      <SendBody step={step} run={run} wallets={props.props.wallets} />
      <RunButton
        label={run.busy ? "Signing…" : "Sign and send"}
        disabled={run.busy || !proves}
        onClick={() => {
          run.perform({ kind: "send", step }).catch(() => undefined);
        }}
      />
    </Card>
  );
}

function ContinueCard(props: {
  number: number;
  action: Extract<Action, { kind: "continue" }>;
  run: Run;
  onRun: () => void;
}) {
  const { action, run } = props;
  const next = latestAnswer(run.calls)?.answer.next;

  return (
    <Card number={props.number} title="POST /v1/intents/continue" host="intents service">
      {next?.kind === "wait" && (
        <Quiet>
          Waits until {next.message}. Ask again after{" "}
          {new Date(next.checkAfter).toLocaleTimeString()}.
        </Quiet>
      )}
      <Snippets snippets={{ curl: continueSnippet(action.body) }} />
      <RunButton
        label={run.busy ? "Sending…" : "Continue"}
        disabled={run.busy}
        onClick={props.onRun}
      />
    </Card>
  );
}

function BuildCard(props: {
  number: number;
  action: Extract<Action, { kind: "build" }>;
  run: Run;
  onRun: () => void;
}) {
  const { action, run } = props;

  return (
    <Card number={props.number} title="POST /shielded/build" host="your wallet">
      <Quiet>
        Step <code className="type-mono-inline">{action.step}</code> spends private funds, so your
        wallet builds and proves it.
      </Quiet>
      <ChoiceSelect
        label="Prove"
        choices={PROVERS}
        value={run.prover}
        onChange={(value) => run.setProver(value === "service" ? "service" : "wallet")}
      />
      <Snippets snippets={{ curl: buildSnippet(action.spend, run.prover) }} />
      <RunButton
        label={run.busy ? "Building and proving…" : "Build and prove"}
        disabled={run.busy}
        onClick={props.onRun}
      />
    </Card>
  );
}
