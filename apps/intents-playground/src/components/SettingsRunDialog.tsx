import { useSyncExternalStore } from "react";

import { BunkerConsole } from "@/components/BunkerConsole";
import { RunDialog } from "@/components/RunDialog";
import { useBunker, useConnectedWallet } from "@/queries";
import { settingsRequest, settingsRuns } from "@/settings-run";

/// The wallet asks for a text signature before the settings change runs.
export function SettingsRunDialog() {
  const run = useSyncExternalStore(settingsRuns.subscribe, settingsRuns.get);
  const bunker = useBunker().data ?? null;
  const owner = useConnectedWallet()?.account.address ?? null;

  if (run === null || bunker === null || owner === null) return null;

  return (
    <RunDialog
      title={
        run.kind === "lifetime"
          ? `Sets the maximum message lifetime to ${run.seconds} seconds.`
          : "Allows chewing.glass intents to run from this wallet."
      }
      onClose={settingsRuns.close}
    >
      <BunkerConsole
        key={run.serial}
        request={settingsRequest(bunker, owner, run)}
        bunker={bunker}
        ready
        onSent={() => undefined}
        autoRun
      />
    </RunDialog>
  );
}
