import { useEffect, useRef, useSyncExternalStore } from "react";

import type { Wallet } from "@/api";
import { allowPlaygroundRequest, configureRequest } from "@/bunker";
import { Console } from "@/components/Console";
import { useBunker } from "@/queries";
import { settingsRuns } from "@/settings-run";

/// The wallet asks for a text signature before the settings change runs.
export function SettingsRunDialog({
  feePayer,
  wallets,
  onSaved,
}: {
  feePayer: string;
  wallets: Wallet[];
  onSaved: () => void;
}) {
  const run = useSyncExternalStore(settingsRuns.subscribe, settingsRuns.get);
  const bunker = useBunker().data ?? null;
  const dialog = useRef<HTMLDialogElement>(null);
  const open = run !== null && bunker !== null;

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
            : "Allows approved chewing.glass intents to run from this bunker."}
        </span>
        <button type="button" className="btn btn-sec-sm" onClick={settingsRuns.close}>
          Close
        </button>
      </div>
      <Console
        key={run.serial}
        request={
          run.kind === "lifetime"
            ? configureRequest(bunker, feePayer, run.seconds)
            : allowPlaygroundRequest(bunker, feePayer)
        }
        recipe="static"
        tamper={false}
        ready={feePayer !== ""}
        wallets={wallets}
        onSent={() => undefined}
        autoRun
        onFinished={onSaved}
      />
    </dialog>
  );
}
