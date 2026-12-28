// The Try it console of a read interface: one `POST /v1/read` and its outputs. A read signs nothing
// and lands nothing, so its outputs prove nothing onchain (`DESIGN.md`, 4.20).

import { isReadAmount, type ReadAnswer, type ReadBody } from "@intents/client/service";
import { List } from "@solana/ui/list";
import { useState } from "react";
import { api } from "@/api";
import { Card, ErrorView, OutcomeHead, RunButton } from "@/components/CallCard";
import { Snippets } from "@/components/Code";
import { ConsoleHead, timed } from "@/components/Console";
import { Details } from "@/components/Details";
import { JsonView } from "@/components/JsonView";
import { Notice } from "@/components/Notice";
import { Quiet } from "@/components/Pending";
import type { Outcome } from "@/run";
import { readSnippets } from "@/snippets";

interface Props {
  /// The plan request that the form writes. Its one intent names the read.
  request: object;
  ready: boolean;
}

export function ReadConsole({ request, ready }: Props) {
  const [outcome, setOutcome] = useState<Outcome<ReadAnswer> | null>(null);
  const [busy, setBusy] = useState(false);
  const body = readBody(request);

  const read = async () => {
    setBusy(true);
    setOutcome(await timed(() => api.read(body)));
    setBusy(false);
  };

  return (
    <div className="flex min-w-0 flex-col gap-md">
      <ConsoleHead title="Try it" onRunAll={null} runAllDisabled onReset={null} busy={busy} />
      <Card number={1} title="POST /v1/read" host="intents service">
        <Snippets snippets={readSnippets(body)} />
        <RunButton label={busy ? "Reading…" : "Read"} disabled={busy || !ready} onClick={read} />
        {outcome !== null && <ReadResult outcome={outcome} onRetry={read} />}
      </Card>
    </div>
  );
}

function ReadResult({ outcome, onRetry }: { outcome: Outcome<ReadAnswer>; onRetry: () => void }) {
  if (!outcome.ok) {
    return (
      <>
        <OutcomeHead outcome={outcome} okLabel="" />
        <ErrorView error={outcome.error} onRetry={onRetry} />
      </>
    );
  }

  const { value } = outcome;
  const calls = Object.entries(value.rpcCalls).filter(([, count]) => count > 0);

  return (
    <>
      <OutcomeHead outcome={outcome} okLabel="200" />
      <Notice tone="success">{value.message}</Notice>
      {Object.keys(value.outputs).length === 0 && <Quiet>The read returned no outputs.</Quiet>}
      <List.Root aria-label="Outputs">
        {Object.entries(value.outputs).map(([name, output]) => (
          <List.Item key={name}>
            <List.Content>
              <List.Label>{name}</List.Label>
            </List.Content>
            <List.End>
              <List.Value className="wrap-anywhere">
                <OutputValue value={output} />
              </List.Value>
            </List.End>
          </List.Item>
        ))}
      </List.Root>
      <Quiet>
        {value.implementation}, {readKind(value.recipe)} ·{" "}
        {calls.length === 0
          ? "no RPC call, from the cache"
          : calls.map(([method, count]) => `${count} ${method}`).join(", ")}
      </Quiet>
      <Quiet>
        A read lands nothing and proves nothing onchain. A transaction that uses an output still
        bounds its amounts with its own guarantees.
      </Quiet>
      <JsonView value={value} />
    </>
  );
}

function OutputValue({ value }: { value: unknown }) {
  if (isReadAmount(value)) {
    return (
      <span className="flex flex-col items-end">
        <code className="type-mono-sm">{value.uiAmountString}</code>
        <span className="type-body-xs text-subtle">
          {value.amount} base units, {value.decimals} decimals of {value.mint}
        </span>
      </span>
    );
  }

  if (!Array.isArray(value)) return <code className="type-mono-sm">{String(value)}</code>;

  return (
    <Details summary={`${value.length} items`}>
      <ol className="flex flex-col gap-3xs">
        {value.map((item) => (
          <li key={String(item)}>
            <code className="type-mono-xs">{String(item)}</code>
          </li>
        ))}
      </ol>
    </Details>
  );
}

/// A read's recipe in words: the `read` recipe reads account bytes, and an endpoint answers a list.
function readKind(recipe: string): string {
  if (recipe === "read") return "a static read";
  if (recipe === "remote outputs") return "an endpoint's read";

  return `a ${recipe} read`;
}

/// The read that the plan request's one intent names.
function readBody(request: object): ReadBody {
  const intents = Reflect.get(request, "intents");
  const intent: Record<string, unknown> = Array.isArray(intents) ? (intents[0] ?? {}) : {};

  return {
    interface: String(intent.interface ?? ""),
    implementation: String(intent.implementation ?? ""),
    inputs: (intent.inputs as Record<string, unknown> | undefined) ?? {},
  };
}
