// What the guard's delays mean after a text: whether each delayed action can still run, and what a
// new delay costs. A delayed action runs only after `guard.schedule` states it, so the scope must
// allow that interface, and a schedule must be able to state the action. A change that allows more
// runs twice, and its pending change stays ready for 30 days at least, so any wait of the guard fits.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { durationWords } from "@/model/duration";
import { actionNoun, type Catalog, type CatalogAction } from "@/model/publisher-catalog";
import { runsFreely } from "@/model/scope-reach";
import type { ScopeState } from "@/model/scope-state";

/// The delay of one interface at one major, as the guard keys it: by the scope key of
/// `<id>@^<major>`. `id` is the interface without a version, such as `solana.org/labels.add`, or the
/// scope key of a delay that the catalog does not list, whose `major` is then `null`.
export interface NamedDelay {
  id: string;
  major: number | null;
  delaySeconds: number;
}

const sameDelay = (one: NamedDelay, other: Pick<NamedDelay, "id" | "major">) =>
  one.id === other.id && one.major === other.major;

export interface DelayFindings {
  /// Why the text must not run.
  problems: string[];
  notes: string[];
  dangers: string[];
}

const SCHEDULE = "solana.org/guard.schedule";
const LONGEST_SECONDS = 30 * 24 * 60 * 60;

/// Why no schedule can state an intent of `action`, or `null` when one can. The registry renders a
/// scheduled action in the text of its schedule, and nothing runs it until the owner signs it again.
export function unschedulableReason(action: CatalogAction): string | null {
  const inputs = action.definition?.inputs ?? [];
  if (inputs.some((input) => input.type === "intent"))
    return "it states another action, and a scheduled action cannot hold one";
  if (inputs.some((input) => JSON.stringify(input.display ?? {}).includes("{outputs.")))
    return "its amounts use values that only its run measures";
  if (
    action.providers.length > 0 &&
    action.providers.every((provider) => provider.schedulable === false)
  )
    return "each of its providers builds it outside the registry or runs it directly, so no schedule can show it";

  return null;
}

const runs = (name: string) => (intent: IntentRequest) =>
  intent.interface.startsWith(`solana.org/${name}@`);

/// The interface and the major that a delay action names.
const targetOf = (intent: IntentRequest) => ({
  id: `${String(intent.inputs.organization ?? "solana.org")}/${String(intent.inputs.action ?? "")}`,
  major: Number(intent.inputs.major ?? Number.NaN),
});

/// The delays after `intents`, on top of `existing`. A removal goes before a new delay of its action
/// at its major.
function delaysAfter(existing: readonly NamedDelay[], intents: readonly IntentRequest[]) {
  const removed = intents.filter(runs("guard.removeDelay")).map(targetOf);
  const added = intents.filter(runs("guard.delayAction")).map((intent) => ({
    ...targetOf(intent),
    delaySeconds: Number(intent.inputs.delaySeconds ?? 0),
  }));
  const kept = existing.filter(
    (delay) =>
      !removed.some((target) => sameDelay(delay, target)) &&
      !added.some((other) => sameDelay(other, delay))
  );

  return { added, all: [...kept, ...added].filter((delay) => delay.delaySeconds > 0) };
}

/// The action of `delay` as a noun, or its id when the catalog does not list it. A major other than
/// the head's names its number.
const nounOf = (catalog: Catalog, delay: Pick<NamedDelay, "id" | "major">) => {
  const action = catalog.actions.find((one) => one.id === delay.id);
  if (action === undefined) return delay.id;

  const noun = actionNoun(action);
  return delay.major === null || delay.major === action.major
    ? noun
    : `${noun} at major ${delay.major}`;
};

const withArticle = (noun: string) => `${/^[aeiou]/i.test(noun) ? "An" : "A"} ${noun}`;

/// What the delays after `intents` mean under `after`, the own scope that the text leaves.
export function delayFindings(
  intents: readonly IntentRequest[],
  existing: readonly NamedDelay[],
  after: ScopeState,
  catalog: Catalog
): DelayFindings {
  const { added, all } = delaysAfter(existing, intents);
  const noun = (delay: Pick<NamedDelay, "id" | "major">) => nounOf(catalog, delay);
  const tooLong = added.find((delay) => delay.delaySeconds >= LONGEST_SECONDS);
  // A catalog that does not list guard.schedule says nothing about it, so it refuses nothing.
  const knowsSchedule = catalog.actions.some((action) => action.id === SCHEDULE);
  const unschedulable = knowsSchedule && all.length > 0 && !runsFreely(after, catalog, SCHEDULE);
  const unstated = added.flatMap((delay) => {
    const action = catalog.actions.find((one) => one.id === delay.id);
    const reason = action === undefined ? null : unschedulableReason(action);

    return reason === null
      ? []
      : [`${withArticle(noun(delay))} cannot wait: ${reason}. A wait would stop it for good.`];
  });

  const problems = [
    ...(tooLong === undefined
      ? []
      : [
          "A wait must be shorter than 30 days, so that a change of the scope that waits can still finish.",
        ]),
    ...(unschedulable
      ? [
          `After this, the scope does not allow guard.schedule, which starts each wait. These actions could never run again: ${all.map(noun).join(", ")}.`,
        ]
      : []),
    ...unstated,
  ];
  const raised = added.filter((delay) =>
    existing.some((old) => sameDelay(old, delay) && old.delaySeconds < delay.delaySeconds)
  );
  const notes = [
    ...added
      .filter((delay) => delay.delaySeconds > 0)
      .map(
        (delay) =>
          `Each ${noun(delay)} will then wait ${durationWords(delay.delaySeconds)}: you schedule it, wait, then sign it again.`
      ),
    ...raised.map(
      (delay) =>
        `A longer wait restarts each waiting ${noun(delay)}: cancel it and schedule it again.`
    ),
  ];
  const dangers =
    after.lock !== "editable" && added.length > 0
      ? [
          "This scope only lets the guard's rules get stricter now, so no wait can be shortened or removed later.",
        ]
      : [];

  return { problems, notes, dangers };
}
