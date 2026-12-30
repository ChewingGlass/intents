import type { ImplementationDefinition, ListedImplementation } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import {
  admittedBy,
  measuredPrograms,
  unguardedIntents,
  unguardedTitles,
  unguardedWarning,
  writtenPrograms,
} from "@/model/guard-coverage";

// biome-ignore lint/security/noSecrets: a public program id.
const SQUADS = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";
const SYSTEM = "11111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a public program id.
const TOKEN = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
// biome-ignore lint/security/noSecrets: a public program id.
const REGISTRY = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
const MEASURED = measuredPrograms([REGISTRY]);

function listed(id: string, overrides: Partial<ListedImplementation> = {}): ListedImplementation {
  return {
    id,
    organization: id.split("/")[0] ?? "",
    name: id.split("/")[1] ?? "",
    address: SYSTEM,
    head: "1.0.0",
    updateAuthority: SYSTEM,
    versions: [{ version: "1.0.0", publishSlot: "1", approved: true, removed: false, tier: 0 }],
    shown: "1.0.0",
    deprecation: null,
    paused: false,
    interface: "solana.org/token.transfer",
    approved: true,
    programName: id.split("/")[1]?.split(".")[0] ?? "",
    restrictions: "notStated",
    ...overrides,
  };
}

function document(
  id: string,
  invoked: string[] | null,
  owners: string[] = []
): ImplementationDefinition {
  return {
    id,
    version: "1.0.0",
    cluster: SYSTEM,
    implements: "solana.org/token.transfer@^1",
    recipe: { kind: "static" },
    message: "",
    postConditions: invoked === null ? [] : [{ invokesOnly: invoked }],
    accountKinds: owners.map((owner) => ({ name: "kind", owner, authorities: [] })),
    restrictions: "notStated",
  };
}

describe("admittedBy", () => {
  const implementations = [
    listed("solana.org/system.token.transfer"),
    listed("solana.org/squads.v4.approve", { interface: "solana.org/multisig.approve" }),
    listed("ore.com/ore.mine", { interface: "ore.com/mine" }),
    listed("chewing.glass/paused", { paused: true }),
    listed("chewing.glass/unapproved", { approved: false }),
  ];
  const ids = (rule: string) => admittedBy(rule, implementations).map((entry) => entry.id);

  it("admits the live implementations of an organization", () => {
    expect(ids("org:solana.org")).toEqual([
      "solana.org/system.token.transfer",
      "solana.org/squads.v4.approve",
    ]);
  });

  it("admits the implementations of an interface, whatever limits follow", () => {
    expect(ids("interface:solana.org/multisig.approve@^1 where amount <= 1")).toEqual([
      "solana.org/squads.v4.approve",
    ]);
  });

  it("admits one implementation version, and nothing for an unknown kind", () => {
    expect(ids("impl:ore.com/ore.mine@1.0.0")).toEqual(["ore.com/ore.mine"]);
    expect(ids("impl:ore.com/ore.mine@2.0.0")).toEqual([]);
    expect(ids("unknown:ore.com/ore.mine")).toEqual([]);
  });
});

describe("unguardedIntents", () => {
  it("leaves out an intent whose programs the guard measures", () => {
    expect(unguardedIntents([document("a/transfer", [SYSTEM, TOKEN, REGISTRY])], MEASURED)).toEqual(
      []
    );
  });

  it("names the programs of declared kinds and invoked programs that the guard does not measure", () => {
    const squads = document("solana.org/squads.v4.approve", [SQUADS], [SQUADS]);

    expect(writtenPrograms(squads)).toEqual([SQUADS]);
    expect(unguardedIntents([squads], MEASURED)).toEqual([
      { implementation: "solana.org/squads.v4.approve", programs: [SQUADS] },
    ]);
  });

  it("reads the programs of a static recipe that states no invokesOnly", () => {
    const send = {
      ...document("solana.org/system.token.transfer", null),
      recipe: { kind: "static" as const, instructions: [{ program: SYSTEM }] },
    };
    const other = {
      ...document("a/other", null),
      recipe: { kind: "static" as const, instructions: [{ program: SYSTEM }, { program: SQUADS }] },
    };

    expect(unguardedIntents([send], MEASURED)).toEqual([]);
    expect(unguardedIntents([other], MEASURED)).toEqual([
      { implementation: "a/other", programs: [SQUADS] },
    ]);
  });

  it("leaves out a read, which writes no account", () => {
    const read = { ...document("a/balance", null), recipe: { kind: "read" as const } };

    expect(unguardedIntents([read], MEASURED)).toEqual([]);
  });

  it("counts an intent that states no invokesOnly as unguarded", () => {
    const silent = document("a/remote", null);

    expect(writtenPrograms(silent)).toBeNull();
    expect(unguardedIntents([silent], MEASURED)).toEqual([
      { implementation: "a/remote", programs: [] },
    ]);
  });
});

describe("unguardedWarning", () => {
  it("is null when the guard limits every action", () => {
    expect(unguardedWarning([])).toBeNull();
  });

  it("counts the actions", () => {
    expect(unguardedWarning(["Approve", "Execute"])).toMatch(
      /^The guard does not limit 2 actions\./
    );
    expect(unguardedWarning(["Approve"])).toMatch(/^The guard does not limit 1 action\. It writes/);
  });
});

describe("unguardedTitles", () => {
  const provider = (id: string) => ({
    candidate: {
      id,
      version: "1.0.0",
      interfaceId: "solana.org/multisig.approve",
      interfaceMajor: 1,
    },
    publisher: "solana.org",
    name: id,
    restrictions: null,
  });
  const catalog = {
    publishers: [],
    defaults: null,
    actions: [
      {
        id: "solana.org/multisig.approve",
        publisher: "solana.org",
        major: 1,
        majors: [1],
        title: "Approve … of multisig …",
        family: "Multisigs",
        approveNewVersions: false,
        providers: [
          provider("solana.org/squads.v4.approve"),
          provider("solana.org/squads.v3.approve"),
        ],
        definition: null,
      },
    ],
  };

  it("names each action once by its short title, and an unlisted one by its name", () => {
    const intents = [
      "solana.org/squads.v4.approve",
      "solana.org/squads.v3.approve",
      "a/token.balance",
    ].map((implementation) => ({ implementation, programs: [] }));

    expect(unguardedTitles(intents, catalog)).toEqual(["Approve", "Token balance"]);
  });
});
