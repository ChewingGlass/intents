import { BunkerConsole } from "@/components/BunkerConsole";
import { RunDialog } from "@/components/RunDialog";
import { labelRuns } from "@/label-runs";
import { labelsAddRequest } from "@/labels";
import { useBunker, useConnectedWallet, useLabelRun, useRefreshBook } from "@/queries";

/// The open label run, over the page. The run makes every call itself, because the person already
/// chose the labels. The wallet still asks before it signs each text.
export function LabelRunDialog() {
  const run = useLabelRun();
  const bunker = useBunker().data ?? null;
  const owner = useConnectedWallet()?.account.address ?? null;
  const refreshBook = useRefreshBook();

  if (run === null || bunker === null || owner === null) return null;

  return (
    <RunDialog
      title={`Adds labels to your book${run.batches.length > 1 ? `, intent ${run.at + 1} of ${run.batches.length}` : ""}.`}
      onClose={labelRuns.close}
    >
      <BunkerConsole
        key={`${run.serial} ${run.at}`}
        request={labelsAddRequest(bunker.systemWallet, owner, run.batches[run.at] ?? [])}
        bunker={bunker}
        ready
        onSent={() => undefined}
        autoRun
        onFinished={() => {
          refreshBook();
          labelRuns.advance();
        }}
      />
    </RunDialog>
  );
}
