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

const delay = (action: string, seconds: number): IntentRequest => ({
  interface: "solana.org/guard.delayAction@2.0.0",
  implementation: "solana.org/intents.guard.delayAction@2.0.0",
  inputs: {
    scope: "Own",
    organization: "solana.org",
    action,
    major: "1",
    delaySeconds: String(seconds),
  },
});

const removal = (action: string): IntentRequest => ({
  interface: "solana.org/guard.removeDelay@1.1.0",
  implementation: "solana.org/intents.guard.removeDelay@1.1.0",
  inputs: { scope: "Own", organization: "solana.org", action, major: "1" },
});

describe("delayFindings", () => {
  it("says what a new delay costs each time", () => {
    const found = delayFindings([delay("labels.add", HOUR)], [], state(), catalog);

    expect(found.problems).toEqual([]);
    expect(found.notes).toEqual([
      expect.stringMatching(
        /will then wait 1 hour each time: you schedule it, wait, then sign it again/
      ),
    ]);
    expect(found.dangers).toEqual([]);
  });

  it("refuses a wait of 30 days or more, which no schedule outlives", () => {
    const found = delayFindings([delay("labels.add", 30 * 24 * HOUR)], [], state(), catalog);

    expect(found.problems).toEqual([expect.stringMatching(/shorter than 30 days/)]);
  });

  it("refuses a scope that cannot schedule a delayed action", () => {
    const existing: NamedDelay[] = [{ id: LABELS_ADD, delaySeconds: HOUR }];
    const noSchedule = state({ allows: [] as unknown as ScopeState["allows"] });

    expect(delayFindings([delay("labels.add", HOUR)], [], noSchedule, catalog).problems).toEqual([
      expect.stringMatching(/does not allow guard.schedule.*could never run again/),
    ]);
    expect(delayFindings([delay("labels.add", HOUR)], [], noSchedule, CATALOG).problems).toEqual(
      []
    );
    expect(delayFindings([], existing, noSchedule, catalog).problems).toHaveLength(1);
    expect(delayFindings([removal("labels.add")], existing, noSchedule, catalog).problems).toEqual(
      []
    );
  });

  it("refuses a delay on a loosening that its second run could never meet", () => {
    const delayed = state({ loosenDelayHours: 24 });

    expect(delayFindings([delay("scope.widen", 48 * HOUR)], [], delayed, catalog).problems).toEqual(
      [expect.stringMatching(/could never finish/)]
    );
    expect(delayFindings([delay("scope.widen", 47 * HOUR)], [], delayed, catalog).problems).toEqual(
      []
    );
    expect(delayFindings([delay("scope.widen", 48 * HOUR)], [], state(), catalog).problems).toEqual(
      []
    );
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
