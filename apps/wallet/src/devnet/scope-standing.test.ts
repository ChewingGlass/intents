import type { BunkerScope } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

import { ADMIN_INTENT_RULE, type AdminIntent } from "@/devnet/admin-intents";
import {
  describeScopeWarning,
  permitsAdminIntent,
  SCOPE_STANDING_LABEL,
  type ScopeEntries,
  scopeEntriesOf,
  scopeStanding,
  scopeWarnings,
} from "@/devnet/scope-standing";

const scoped = (...intents: AdminIntent[]): ScopeEntries => ({
  mode: "scoped",
  entries: [
    { name: "interface:chewing.glass/token.transfer@^1" },
    ...intents.map((intent) => ({ name: ADMIN_INTENT_RULE[intent] })),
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
    for (const intent of Object.keys(ADMIN_INTENT_RULE) as AdminIntent[])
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

describe("scopeEntriesOf", () => {
  const entries = [{ name: "interface:chewing.glass/token.transfer@^1", kind: 1 }];
  const standing = (mode: BunkerScope["mode"]) => scopeStanding(scopeEntriesOf({ mode, entries }));

  it("keeps the standing of each onchain mode as the migration maps it", () => {
    expect(standing("open")).toBe("editable");
    expect(standing("scoped")).toBe("editable");
    expect(standing("narrowOnly")).toBe("narrowOnly");
    expect(standing("frozen")).toBe("frozen");
  });

  it("keeps set_owner in every mapped scope", () => {
    for (const mode of ["open", "scoped", "narrowOnly", "frozen"] as const)
      expect(scopeWarnings(scopeEntriesOf({ mode, entries }))).toEqual([]);
  });
});
