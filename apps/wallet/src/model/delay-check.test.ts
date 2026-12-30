import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it } from "vitest";
import { delayFindings, type NamedDelay } from "@/model/delay-check";
import type { Catalog } from "@/model/publisher-catalog";
import type { ScopeState } from "@/model/scope-state";
import { CATALOG, LABELS_ADD } from "@/test/catalog";

const HOUR = 3600;
const SCHEDULE = "solana.org/guard.schedule";

/// The test catalog with guard.schedule, as solana.org publishes it.
const catalog: Catalog = (() => {
  const label = CATALOG.actions.find((action) => action.id === LABELS_ADD);
  if (label === undefined) throw new Error("the test catalog lacks labels.add");

  const providers = label.providers.map((provider) => ({
    ...provider,
    candidate: {
      ...provider.candidate,
      id: "solana.org/intents.guard.schedule",
      interfaceId: SCHEDULE,
    },
  }));
  return {
    ...CATALOG,
    actions: [...CATALOG.actions, { ...label, id: SCHEDULE, title: "Schedule", providers }],
  };
})();

const state = (overrides: Partial<ScopeState> = {}): ScopeState => ({
  allows: [{ rule: "org:solana.org", limits: [] }] as unknown as ScopeState["allows"],
  restrictions: [],
  lock: "editable",
  authority: "Vault",
  follows: null,
  loosenDelayHours: 0,
  guards: [],
  ...overrides,
});

const delay = (action: string, seconds: number, major = "1"): IntentRequest => ({
  interface: "solana.org/guard.delayAction@3.0.0",
  implementation: "solana.org/intents.guard.delayAction@3.0.0",
  inputs: {
    scope: "Own",
    organization: "solana.org",
    action,
    major,
    delaySeconds: String(seconds),
  },
});

const removal = (action: string, major = "1"): IntentRequest => ({
  interface: "solana.org/guard.removeDelay@2.0.0",
  implementation: "solana.org/intents.guard.removeDelay@2.0.0",
  inputs: { scope: "Own", organization: "solana.org", action, major },
});

describe("delayFindings", () => {
  it("says what a new delay costs each time", () => {
    const found = delayFindings([delay("labels.add", HOUR)], [], state(), catalog);

    expect(found.problems).toEqual([]);
    expect(found.notes).toEqual([
      "Each name will then wait 1 hour: you schedule it, wait, then sign it again.",
    ]);
    expect(found.dangers).toEqual([]);
  });

  it("says that a longer wait restarts the waiting actions of its kind", () => {
    const existing: NamedDelay[] = [{ id: LABELS_ADD, major: 1, delaySeconds: HOUR }];
    const notes = (seconds: number) =>
      delayFindings([delay("labels.add", seconds)], existing, state(), catalog).notes;

    expect(notes(2 * HOUR)).toContainEqual(
      "A longer wait restarts each waiting name: cancel it and schedule it again."
    );
    expect(notes(HOUR / 2)).toHaveLength(1);
  });

  it("refuses a wait of 30 days or more, which a waiting scope change might not meet", () => {
    const found = delayFindings([delay("labels.add", 30 * 24 * HOUR)], [], state(), catalog);

    expect(found.problems).toEqual([expect.stringMatching(/shorter than 30 days/)]);
  });

  it("refuses a scope that cannot schedule a delayed action", () => {
    const existing: NamedDelay[] = [{ id: LABELS_ADD, major: 1, delaySeconds: HOUR }];
    const noSchedule = state({ allows: [] as unknown as ScopeState["allows"] });

    expect(delayFindings([delay("labels.add", HOUR)], [], noSchedule, catalog).problems).toEqual([
      expect.stringMatching(/does not allow guard.schedule.*could never run again: name\.$/),
    ]);
    expect(delayFindings([delay("labels.add", HOUR)], [], noSchedule, CATALOG).problems).toEqual(
      []
    );
    expect(delayFindings([], existing, noSchedule, catalog).problems).toHaveLength(1);
    expect(delayFindings([removal("labels.add")], existing, noSchedule, catalog).problems).toEqual(
      []
    );
  });

  it("keeps the delay of each major apart", () => {
    const existing: NamedDelay[] = [
      { id: LABELS_ADD, major: 1, delaySeconds: HOUR },
      { id: LABELS_ADD, major: 2, delaySeconds: HOUR },
    ];
    const noSchedule = state({ allows: [] as unknown as ScopeState["allows"] });
    const problems = (intents: IntentRequest[]) =>
      delayFindings(intents, existing, noSchedule, catalog).problems;

    expect(problems([removal("labels.add", "2")])).toEqual([
      expect.stringMatching(/could never run again: name\.$/),
    ]);
    expect(problems([removal("labels.add", "1")])).toEqual([
      expect.stringMatching(/could never run again: name at major 2\.$/),
    ]);
    expect(problems([removal("labels.add", "1"), removal("labels.add", "2")])).toEqual([]);
    expect(delayFindings([delay("labels.add", HOUR, "2")], [], state(), catalog).notes).toEqual([
      "Each name at major 2 will then wait 1 hour: you schedule it, wait, then sign it again.",
    ]);
  });

  it("lets a loosening wait as long as any other action", () => {
    const delayed = state({ loosenDelayHours: 1 });

    expect(
      delayFindings([delay("scope.widen", 29 * 24 * HOUR)], [], delayed, catalog).problems
    ).toEqual([]);
  });

  it("refuses a wait on an action that no schedule can state", () => {
    const label = catalog.actions.find((action) => action.id === LABELS_ADD);
    if (label === undefined) throw new Error("the test catalog lacks labels.add");
    const direct = label.providers.map((provider) => ({ ...provider, schedulable: false }));
    const withAction = (action: typeof label): Catalog => ({
      ...catalog,
      actions: catalog.actions.map((one) => (one.id === LABELS_ADD ? action : one)),
    });
    const refused = (action: typeof label) =>
      delayFindings([delay("labels.add", HOUR)], [], state(), withAction(action)).problems;
    const definition = label.definition;
    if (definition === null) throw new Error("the test catalog lacks the labels.add document");
    const stating = {
      ...definition,
      inputs: [...definition.inputs, { name: "action", type: "intent" }],
    };

    expect(refused({ ...label, providers: direct })).toEqual([
      expect.stringMatching(/cannot wait: each of its providers builds it outside the registry/),
    ]);
    expect(refused({ ...label, definition: stating })).toEqual([
      expect.stringMatching(/cannot wait: it states another action/),
    ]);
    expect(refused(label)).toEqual([]);
  });

  it("warns that a scope that only allows less keeps each wait for ever", () => {
    const found = delayFindings(
      [delay("labels.add", HOUR)],
      [],
      state({ lock: "narrowOnly" }),
      catalog
    );

    expect(found.dangers).toEqual([expect.stringMatching(/no wait can be shortened or removed/)]);
  });
});
