// What the guard's delays mean after a text: whether each delayed action can still run, and what a
// new delay costs. A delayed action needs `guard.schedule`. A change that allows more runs twice under
// the loosening delay, and each run needs its own schedule, so a guard delay of two loosening delays or
// more never lets the second run come in time.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { durationWords } from "@/model/duration";
import type { Catalog } from "@/model/publisher-catalog";
import { runsFreely } from "@/model/scope-reach";
import type { ScopeState } from "@/model/scope-state";

/// The delay of one interface, by its id without a version, such as `solana.org/labels.add`.
export interface NamedDelay {
  id: string;
  delaySeconds: number;
}

export interface DelayFindings {
  /// Why the text must not run.
  problems: string[];
  notes: string[];
  dangers: string[];
}

const SCHEDULE = "solana.org/guard.schedule";
const LONGEST_SECONDS = 30 * 24 * 60 * 60;
const SECONDS_PER_HOUR = 3600;

/// The changes that wait for the scope's loosening delay, so each runs twice.
const LOOSENINGS = [
  "solana.org/scope.widen",
  "solana.org/scope.story.allowPublisher",
  "solana.org/scope.story.allowAction",
  "solana.org/scope.story.allowProvider",
  "solana.org/scope.story.stopFollowing",
  "solana.org/scope.follow",
  "solana.org/scope.setAuthority",
  "solana.org/scope.setLoosenDelay",
  "solana.org/scope.setMaxMessageAge",
  "solana.org/scope.setMinimumVersionAge",
];

const runs = (name: string) => (intent: IntentRequest) =>
  intent.interface.startsWith(`solana.org/${name}@`);

const targetOf = (intent: IntentRequest) =>
  `${String(intent.inputs.organization ?? "solana.org")}/${String(intent.inputs.action ?? "")}`;

/// The delays after `intents`, on top of `existing`. A removal goes before a new delay of its action.
function delaysAfter(existing: readonly NamedDelay[], intents: readonly IntentRequest[]) {
  const removed = new Set(intents.filter(runs("guard.removeDelay")).map(targetOf));
  const added = intents.filter(runs("guard.delayAction")).map((intent) => ({
    id: targetOf(intent),
    delaySeconds: Number(intent.inputs.delaySeconds ?? 0),
  }));
  const kept = existing.filter(
    ({ id }) => !removed.has(id) && !added.some((delay) => delay.id === id)
  );

  return { added, all: [...kept, ...added].filter((delay) => delay.delaySeconds > 0) };
}

const titleOf = (catalog: Catalog, id: string) =>
  catalog.actions.find((action) => action.id === id)?.title ?? id;

function strandedLoosening(delays: readonly NamedDelay[], after: ScopeState): NamedDelay | null {
  const loosen = after.loosenDelayHours * SECONDS_PER_HOUR;
  if (loosen === 0) return null;

  return (
    delays.find(({ id, delaySeconds }) => LOOSENINGS.includes(id) && delaySeconds >= 2 * loosen) ??
    null
  );
}

/// What the delays after `intents` mean under `after`, the own scope that the text leaves.
export function delayFindings(
  intents: readonly IntentRequest[],
  existing: readonly NamedDelay[],
  after: ScopeState,
  catalog: Catalog
): DelayFindings {
  const { added, all } = delaysAfter(existing, intents);
  const title = (id: string) => titleOf(catalog, id);
  const tooLong = added.find((delay) => delay.delaySeconds >= LONGEST_SECONDS);
  // A catalog that does not list guard.schedule says nothing about it, so it refuses nothing.
  const knowsSchedule = catalog.actions.some((action) => action.id === SCHEDULE);
  const unschedulable = knowsSchedule && all.length > 0 && !runsFreely(after, catalog, SCHEDULE);
  const stranded = strandedLoosening(all, after);

  const problems = [
    ...(tooLong === undefined
      ? []
      : ["A wait must be shorter than 30 days, because a schedule lasts at most 30 days."]),
    ...(unschedulable
      ? [
          `After this, the scope does not allow guard.schedule, which starts each wait. ${all.map((delay) => title(delay.id)).join(", ")} could never run again.`,
        ]
      : []),
    ...(stranded === null
      ? []
      : [
          `${title(stranded.id)} could never finish. It allows more, so it runs twice, the second time within ${durationWords(after.loosenDelayHours * SECONDS_PER_HOUR)} after its first wait. A wait of ${durationWords(stranded.delaySeconds)} before each run is too long for that.`,
        ]),
  ];
  const notes = added
    .filter((delay) => delay.delaySeconds > 0)
    .map(
      (delay) =>
        `${title(delay.id)} will then wait ${durationWords(delay.delaySeconds)} each time: you schedule it, wait, then sign it again.`
    );
  const dangers =
    after.lock !== "editable" && added.length > 0
      ? [
          "This scope only lets the guard's rules get stricter now, so no wait can be shortened or removed later.",
        ]
      : [];

  return { problems, notes, dangers };
}
