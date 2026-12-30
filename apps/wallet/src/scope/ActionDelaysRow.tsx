// The delays of the scope guard, each named by its action. A timing rule names its interface only by
// the interface's scope key, so the row derives the key of each action of the catalog to name it.

import { useQuery } from "@tanstack/react-query";

import { useGuardSchedule } from "@/devnet/guard-schedule";
import { interfaceKeyOf } from "@/devnet/verifier";
import { durationWords } from "@/model/duration";
import { actionNoun, type Catalog } from "@/model/publisher-catalog";
import { guardAction } from "./commands";
import { SettingRow } from "./SettingRow";
import { useScopePage } from "./scope-page-context";

/// Each published major of each action of `catalog` as a noun, by its scope key. A major other than
/// the head's names its number, because a wait applies to one major.
function useActionKeys(catalog: Catalog | undefined) {
  const majors = (catalog?.actions ?? []).flatMap((action) =>
    action.majors.map((major) => ({
      range: `${action.id}@^${major}`,
      noun: major === action.major ? actionNoun(action) : `${actionNoun(action)} at major ${major}`,
    }))
  );

  return useQuery({
    queryKey: ["interface-keys", majors.map((major) => major.range)],
    queryFn: async () =>
      new Map(
        await Promise.all(
          majors.map(async ({ range, noun }) => [await interfaceKeyOf(range), noun] as const)
        )
      ),
    enabled: majors.length > 0,
    staleTime: Number.POSITIVE_INFINITY,
  }).data;
}

export function ActionDelaysRow(props: { locked: string | null }) {
  const page = useScopePage();
  const schedule = useGuardSchedule(page.own.address, page.wallet.vault).data;
  const nouns = useActionKeys(page.catalog);
  const delays = (schedule?.timings ?? []).filter((timing) => timing.delaySeconds > 0);
  const named = delays.map((timing) => {
    const noun = nouns?.get(timing.interfaceKey);
    const subject = noun === undefined ? "An action that this page does not know" : `Each ${noun}`;

    return `${subject} waits ${durationWords(timing.delaySeconds)}`;
  });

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
