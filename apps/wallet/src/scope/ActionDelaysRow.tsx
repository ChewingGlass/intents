// The delays of the scope guard, each named by its action. A timing rule names its interface only by
// the interface's scope key, so the row derives the key of each action of the catalog to name it.

import { useQuery } from "@tanstack/react-query";

import { useGuardSchedule } from "@/devnet/guard-schedule";
import { interfaceKeyOf } from "@/devnet/verifier";
import { durationWords } from "@/model/duration";
import type { Catalog } from "@/model/publisher-catalog";
import { guardAction } from "./commands";
import { SettingRow } from "./SettingRow";
import { useScopePage } from "./scope-page-context";

/// The title of each action of `catalog`, by its scope key.
function useActionKeys(catalog: Catalog | undefined) {
  const actions = catalog?.actions ?? [];

  return useQuery({
    queryKey: ["interface-keys", actions.map((action) => `${action.id}@^${action.major}`)],
    queryFn: async () =>
      new Map(
        await Promise.all(
          actions.map(
            async (action) =>
              [await interfaceKeyOf(`${action.id}@^${action.major}`), action.title] as const
          )
        )
      ),
    enabled: actions.length > 0,
    staleTime: Number.POSITIVE_INFINITY,
  }).data;
}

export function ActionDelaysRow(props: { locked: string | null }) {
  const page = useScopePage();
  const schedule = useGuardSchedule(page.own.address, page.wallet.vault).data;
  const titles = useActionKeys(page.catalog);
  const delays = (schedule?.timings ?? []).filter((timing) => timing.delaySeconds > 0);
  const named = delays.map(
    (timing) =>
      `${titles?.get(timing.interfaceKey) ?? "An action that this page does not know"} waits ${durationWords(timing.delaySeconds)}`
  );

  return (
    <SettingRow
      title="Wait before an action"
      value={named.length === 0 ? "Off" : `${named.join(". ")}.`}
      protects="A delayed action runs only after you schedule it and its wait passes, so a thief with your key cannot run it at once. You see it under Waiting and can cancel it."
      locked={props.locked}
      starts={[
        { label: "Add a wait", command: [guardAction("delayAction")] },
        ...(delays.length === 0
          ? []
          : [{ label: "Remove a wait", command: [guardAction("removeDelay")] }]),
      ]}
    />
  );
}
