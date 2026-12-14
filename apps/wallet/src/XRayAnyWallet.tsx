// The X-ray's "Any wallet" view: the same intent, posted without a Vector account, comes back as a plain
// transaction that the acting address signs. The registry's checks wrap it the same way.

import { RiShieldCheckLine } from "@remixicon/react";
import { Spinner } from "@solana/ui/spinner";
import { useQuery } from "@tanstack/react-query";

import type { WalletState } from "@/data";
import { explorerLinks, SERVICE_URL } from "@/devnet/config";
import { describeUnknown, failedTransaction } from "@/devnet/errors";
import {
  type InstructionRow,
  type PlainRequest,
  plainRequest,
  planPlain,
} from "@/devnet/plain-plan";
import { ExplorerLinks } from "@/TransactionFailure";
import { Call, Code, Stage } from "@/XRayParts";

function curl(request: PlainRequest): string {
  const url = new URL(`${SERVICE_URL}/v1/intents`, location.href);

  return [
    `curl -X POST ${url.href} \\`,
    `  -H 'content-type: application/json' \\`,
    `  -d '${JSON.stringify(request, null, 2)}'`,
  ].join("\n");
}

export function AnyWallet(props: { prepared: Record<string, unknown>; wallet: WalletState }) {
  const request = plainRequest(props.prepared, props.wallet.vault);
  const lists = [...(props.wallet.offered?.lists.values() ?? [])].flat();
  const plain = useQuery({
    queryKey: ["plain-plan", JSON.stringify(request)],
    queryFn: () => planPlain(request, lists),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
  });

  return (
    <ol className="grid gap-md lg:grid-cols-2">
      <Stage
        number={1}
        lead="Not a Vector account? Post the same intent for any wallet."
        calls={<Call call="POST /v1/intents" request={request} response={plain.data?.answer} />}
      >
        <Code copy>{curl(request)}</Code>
      </Stage>
      <Stage
        number={2}
        lead="You get a plain transaction to sign. The registry checks it the same way."
      >
        {plain.isPending && (
          <span className="flex items-center gap-xs type-body-sm text-subtle">
            <Spinner aria-hidden /> Building
          </span>
        )}
        {plain.isError && (
          <div role="alert" className="flex flex-col gap-2xs">
            <p className="type-body-sm text-danger wrap-anywhere">{describeUnknown(plain.error)}</p>
            <ExplorerLinks links={explorerLinks(failedTransaction(plain.error))} />
          </div>
        )}
        {plain.data !== undefined && <Instructions rows={plain.data.rows} />}
      </Stage>
    </ol>
  );
}

/// The registry's own instructions stand flush; the ones that the implementation built sit indented
/// between them.
function Instructions(props: { rows: InstructionRow[] }) {
  return (
    <div className="flex flex-col gap-xs">
      <span className="type-body-xs text-subtle">Instructions</span>
      <ol className="flex flex-col gap-2xs">
        {props.rows.map((row, index) => (
          <li
            // biome-ignore lint/suspicious/noArrayIndexKey: an instruction's index is its position.
            key={index}
            className={`flex items-start gap-xs rounded-item bg-sunken px-sm py-xs type-body-sm ${row.role === "built" ? "ms-lg" : ""}`}
          >
            {row.role !== "built" && (
              <RiShieldCheckLine
                aria-hidden
                className="mt-0.5 size-icon-xs shrink-0 text-success"
              />
            )}
            <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-xs wrap-anywhere">
              <span>{row.program}</span>
              {row.name !== null && <span className="type-mono-xs text-subtle">{row.name}</span>}
            </span>
            <span className="shrink-0 type-body-xs text-subtle">
              {row.accounts} {row.accounts === 1 ? "account" : "accounts"}
            </span>
          </li>
        ))}
      </ol>
    </div>
  );
}
