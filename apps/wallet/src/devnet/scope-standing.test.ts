import { describe, expect, it } from "vitest";

import { ADMIN_INTENT_RULES, type AdminIntent, SET_OWNER_RULE } from "@/devnet/admin-intents";
import {
  describeScopeWarning,
  editWarnings,
  permitsAdminIntent,
  permitsSetOwnerTo,
  SCOPE_STANDING_LABEL,
  type ScopeEntries,
  scopeAfter,
  scopeStanding,
  scopeWarnings,
} from "@/devnet/scope-standing";

const scoped = (...intents: AdminIntent[]): ScopeEntries => ({
  mode: "scoped",
  entries: [
    { name: "interface:chewing.glass/token.transfer@^1" },
    ...intents.flatMap((intent) => ADMIN_INTENT_RULES[intent].map((name) => ({ name }))),
  ],
});

describe("scopeStanding", () => {
  it("calls an open scope editable", () => {
    expect(scopeStanding({ mode: "open", entries: [] })).toBe("editable");
  });

  it("calls a scope that permits widen_scope editable, with or without narrow_scope", () => {
    expect(scopeStanding(scoped("widenScope", "narrowScope"))).toBe("editable");
    expect(scopeStanding(scoped("widenScope"))).toBe("editable");
  });

  it("calls a scope that permits only narrow_scope narrow only", () => {
    expect(scopeStanding(scoped("narrowScope", "setOwner"))).toBe("narrowOnly");
  });

  it("calls a scope that permits neither frozen", () => {
    expect(scopeStanding(scoped("setOwner", "configure"))).toBe("frozen");
    expect(scopeStanding({ mode: "scoped", entries: [] })).toBe("frozen");
  });

  it("names each standing", () => {
    expect(Object.values(SCOPE_STANDING_LABEL)).toEqual(["Editable", "Narrow only", "Frozen"]);
  });
});

describe("permitsAdminIntent", () => {
  it("permits every admin intent in an open scope", () => {
    for (const intent of Object.keys(ADMIN_INTENT_RULES) as AdminIntent[])
      expect(permitsAdminIntent({ mode: "open", entries: [] }, intent)).toBe(true);
  });

  it("permits an admin intent in a scoped scope only through its own entry", () => {
    const scope = scoped("narrowScope");

    expect(permitsAdminIntent(scope, "narrowScope")).toBe(true);
    expect(permitsAdminIntent(scope, "widenScope")).toBe(false);
    expect(permitsAdminIntent(scope, "setOwner")).toBe(false);
  });
});

describe("scopeWarnings", () => {
  it("warns when a scoped scope does not permit set_owner", () => {
    const warnings = scopeWarnings(scoped("widenScope", "narrowScope"));

    expect(warnings).toEqual([{ kind: "setOwnerNotPermitted" }]);
    expect(warnings.map(describeScopeWarning)[0]).toContain("owner key can never change");
  });

  it("gives no warning when the scope permits set_owner", () => {
    expect(scopeWarnings(scoped("setOwner"))).toEqual([]);
    expect(scopeWarnings({ mode: "open", entries: [] })).toEqual([]);
  });
});

describe("editWarnings", () => {
  const holding = scoped("narrowScope", "setOwner");

  it("warns when a narrowing drops the owner.set rules", () => {
    const edit = {
      kind: "narrow",
      remove: [...ADMIN_INTENT_RULES.setOwner],
      mode: "scoped",
    } as const;

    expect(editWarnings(holding, edit)).toEqual([{ kind: "setOwnerNotPermitted" }]);
  });

  it("adds no warning when the scope already lacks owner.set", () => {
    const edit = { kind: "narrow", remove: [], mode: "scoped" } as const;

    expect(editWarnings(scoped("narrowScope"), edit)).toEqual([]);
  });

  it("keeps an open scope, which permits everything, free of warnings", () => {
    const edit = { kind: "narrow", remove: [], mode: "scoped" } as const;

    expect(scopeAfter({ mode: "open", entries: [] }, edit).mode).toBe("scoped");
    expect(editWarnings({ mode: "open", entries: [] }, edit)).toEqual([
      { kind: "setOwnerNotPermitted" },
    ]);
  });

  it("gives no warning when a widening keeps the owner.set rules", () => {
    const edit = {
      kind: "widen",
      add: ["interface:chewing.glass/token.transfer@^1"],
      mode: "scoped",
    } as const;

    expect(editWarnings(holding, edit)).toEqual([]);
  });
});

describe("permitsSetOwnerTo", () => {
  it("permits only the kind whose rule the scope holds", () => {
    const scope: ScopeEntries = { mode: "scoped", entries: [{ name: SET_OWNER_RULE[1] }] };

    expect(permitsSetOwnerTo(scope, 1)).toBe(true);
    expect(permitsSetOwnerTo(scope, 0)).toBe(false);
  });
});
