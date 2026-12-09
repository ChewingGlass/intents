import { useEffect, useRef, useSyncExternalStore } from "react";

import type { Wallet } from "@/api";
import { configureRequest } from "@/bunker";
import { Console } from "@/components/Console";
import { useBunker } from "@/queries";
import { settingsRuns } from "@/settings-run";

/// The open settings run, over the page. The run makes every call itself, because the person
/// already chose the lifetime. The wallet still asks before it signs the text.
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
        <span>Sets the maximum message lifetime to {run.seconds} seconds.</span>
        <button type="button" className="btn btn-sec-sm" onClick={settingsRuns.close}>
          Close
        </button>
      </div>
      <Console
        key={run.serial}
        request={configureRequest(bunker, feePayer, run.seconds)}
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
