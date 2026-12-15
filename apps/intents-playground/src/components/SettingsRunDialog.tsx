import { useEffect, useRef, useSyncExternalStore } from "react";

import { BunkerConsole } from "@/components/BunkerConsole";
import { useBunker, useConnectedWallet } from "@/queries";
import { settingsRequest, settingsRuns } from "@/settings-run";

/// The wallet asks for a text signature before the settings change runs.
export function SettingsRunDialog() {
  const run = useSyncExternalStore(settingsRuns.subscribe, settingsRuns.get);
  const bunker = useBunker().data ?? null;
  const owner = useConnectedWallet()?.account.address ?? null;
  const dialog = useRef<HTMLDialogElement>(null);
  const open = run !== null && bunker !== null && owner !== null;

  useEffect(() => {
    if (open) dialog.current?.showModal();
  }, [open]);

  if (!open) return null;

  return (
    <dialog ref={dialog} className="label-run-dialog" onClose={settingsRuns.close}>
      <div className="label-run-head">
        <span>
          {run.kind === "lifetime"
            ? `Sets the maximum message lifetime to ${run.seconds} seconds.`
            : "Allows chewing.glass intents to run from this wallet."}
        </span>
        <button type="button" className="btn btn-sec-sm" onClick={settingsRuns.close}>
          Close
        </button>
      </div>
      <BunkerConsole
        key={run.serial}
        request={settingsRequest(bunker, owner, run)}
        bunker={bunker}
        ready
        onSent={() => undefined}
        autoRun
      />
    </dialog>
  );
}
