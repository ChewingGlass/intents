// @vitest-environment jsdom
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { CATALOG } from "@/test/catalog";
import { MAX_SCOPE_ENTRIES } from "./scope";
import { checkScopeLockout, checkScopeText, narrowProblem } from "./scope-lockout";
import type { Session } from "./session";

const calls = vi.hoisted(() => ({
  readScope: vi.fn(),
  readOwnGuardState: vi.fn(),
  readBook: vi.fn(),
  guardSchedule: vi.fn(() => null as unknown),
  namedDelays: vi.fn(() => [] as unknown[]),
}));
vi.mock("@/devnet/scope", async (actual) => ({
  ...(await actual<typeof import("./scope")>()),
  readScope: calls.readScope,
}));
vi.mock("@/devnet/rpc", async (actual) => ({
  ...(await actual<typeof import("./rpc")>()),
  rentExemption: async (bytes: number) => BigInt((128 + bytes) * 6960),
}));
vi.mock("@/devnet/guard-lockout", async (actual) => ({
  ...(await actual<typeof import("./guard-lockout")>()),
  readOwnGuardState: calls.readOwnGuardState,
  guardConfigAddress: async (scope: string) => `${scope}Config`,
}));
vi.mock("@/devnet/registry-labels", () => ({ readBook: calls.readBook }));
vi.mock("@/devnet/scope-limits", () => ({ readEntryLimits: async () => [] }));
vi.mock("@/devnet/catalog", () => ({ readCatalog: async () => CATALOG }));
vi.mock("@/devnet/guard-schedule", () => ({
  readGuardSchedule: async () => calls.guardSchedule(),
  namedDelays: async () => calls.namedDelays(),
}));

const session = {
  wallet: { vault: "Vault", index: 3, scope: { kind: "own", address: "Own" } },
} as unknown as Session;
const scope = {
  address: "Own",
  kind: "own",
  creator: "Vault",
  lock: "editable",
  authority: "Vault",
  loosenDelayHours: 0,
  follows: null,
  guards: [],
  rules: ["org:chewing.glass", "org:solana.org"].map((rule) => ({ rule, limits: [] })),
  restrictions: [],
};
const WIDEN = "interface:solana.org/scope.widen@^1";
const removing = (...remove: string[]) => ({ remove, replace: [] });

const intent = (name: string, inputs: Record<string, unknown>) =>
  ({ interface: `solana.org/${name}@^1`, inputs }) as unknown as IntentRequest;

beforeEach(() => {
  calls.readScope.mockReset().mockResolvedValue(scope);
  calls.readBook
    .mockReset()
    .mockResolvedValue([{ address: "Vault", name: "Savings", kind: "wallet" }]);
  calls.readOwnGuardState.mockReset().mockResolvedValue({
    scope: "Own",
    vault: "Vault",
    config: "Config",
    stored: null,
    counterExists: false,
  });
});

describe("a narrowing", () => {
  it("runs while the scope holds each removed rule", () => {
    expect(narrowProblem(scope, [], removing("org:chewing.glass"))).toBeNull();
    expect(narrowProblem(scope, [WIDEN], removing(WIDEN))).toBeNull();
  });

  it("does not count an added rule that a delay holds back", () => {
    const delayed = { ...scope, loosenDelayHours: 24 };

    expect(narrowProblem(delayed, [WIDEN], removing(WIDEN))).toContain(`no rule ${WIDEN}`);
  });

  it("removes a restriction without looking for its rule among the allow entries", () => {
    expect(narrowProblem(scope, [], removing("deny:interface:a.b/c@^1"))).toBeNull();
  });

  it("is refused without a rule and with a rule that the scope lacks", () => {
    expect(narrowProblem(scope, [], removing())).toContain("Name the rules");
    expect(narrowProblem(scope, [], removing("org:other"))).toContain("no rule org:other");
  });
});

describe("the check of a planned text", () => {
  it("reads no scope for a text that changes neither the scope nor its guard", async () => {
    await expect(checkScopeLockout([intent("token.transfer", {})], session)).resolves.toBeNull();

    expect(calls.readScope).not.toHaveBeenCalled();
  });

  it("refuses a guard on the followed scope", async () => {
    calls.readScope.mockResolvedValue({ ...scope, follows: "Followed" });

    await expect(
      checkScopeLockout([intent("scope.addGuard", { scope: "Followed" })], session)
    ).rejects.toMatchObject({ failure: { reason: expect.stringContaining("follows") } });
  });

  it("refuses a cap that turns on the guard of the followed scope", async () => {
    const followed = { ...scope, address: "Followed", authority: "Vault" };
    calls.readScope.mockImplementation(async (address: string) =>
      address === "Followed" ? followed : { ...scope, follows: "Followed" }
    );
    const cap = intent("guard.limitOutflow", { scope: "Followed", authority: "Vault" });

    await expect(checkScopeLockout([cap], session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("follows") },
    });

    const guarded = {
      ...followed,
      guards: [{ program: SCOPE_GUARD_PROGRAM, config: "FollowedConfig" }],
    };
    calls.readScope.mockImplementation(async (address: string) =>
      address === "Followed" ? guarded : { ...scope, follows: "Followed" }
    );
    await expect(checkScopeLockout([cap], session)).resolves.toBeNull();
  });

  const ownCap = intent("guard.limitOutflow", {
    scope: "Own",
    authority: "Vault",
    wallet: "Vault",
    mint: "11111111111111111111111111111111",
    amount: "10000000",
  });

  it("runs a first cap on the own scope as one step, and notes what a follower then needs", async () => {
    await expect(checkScopeLockout([ownCap], session)).resolves.toBeNull();

    const { dangers, notes } = await checkScopeText([ownCap], session);
    expect(dangers).toEqual([]);
    expect(notes?.lines).toContainEqual(
      expect.stringContaining("A bunker that follows this scope then needs its own guard counter")
    );
  });

  it("warns that every follower of a shared scope needs its own counter", async () => {
    const shared = { ...scope, address: "Shared", kind: "indexed", authority: "Vault" };
    calls.readScope.mockImplementation(async (address: string) =>
      address === "Shared" ? shared : scope
    );
    const cap = intent("guard.limitOutflow", {
      scope: "Shared",
      authority: "Vault",
      wallet: "Vault",
    });

    const { dangers } = await checkScopeText([cap], session);
    expect(dangers).toEqual([
      expect.stringContaining("The guard runs for every bunker that follows the scope at Shared"),
    ]);
  });

  it("refuses a cap on the own scope while it follows another scope", async () => {
    calls.readScope.mockResolvedValue({ ...scope, follows: "Followed" });

    await expect(checkScopeLockout([ownCap], session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("Stop following first.") },
    });
  });

  it("refuses a cap on a scope that names the scope guard with another config", async () => {
    const other = { ...scope, guards: [{ program: SCOPE_GUARD_PROGRAM, config: "Elsewhere" }] };
    calls.readScope.mockResolvedValue(other);

    await expect(checkScopeLockout([ownCap], session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("names the scope guard with another config") },
    });
  });

  it("refuses a guard on the own scope until its config exists", async () => {
    await expect(
      checkScopeLockout([intent("scope.addGuard", { scope: "Own" })], session)
    ).rejects.toMatchObject({ failure: { reason: expect.stringContaining("guard") } });
    expect(calls.readOwnGuardState).toHaveBeenCalledWith("Own", "Vault");
  });

  it("refuses a text after which the bunker could never move its funds", async () => {
    const deny = intent("scope.widen", { scope: "Own", entries: ["deny:org:solana.org"] });

    await expect(checkScopeLockout([deny], session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("The funds would stay in the vault for ever.") },
    });
  });

  it("refuses a widening past the most entries that a scope holds, also under a delay", async () => {
    const full = Array.from({ length: MAX_SCOPE_ENTRIES - 2 }, (_, at) => ({
      rule: `org:org${at}`,
      limits: [],
    }));
    calls.readScope.mockResolvedValue({
      ...scope,
      loosenDelayHours: 24,
      rules: [...scope.rules, ...full],
    });
    const widen = intent("scope.widen", { scope: "Own", entries: ["org:ore.com"] });

    await expect(checkScopeLockout([widen], session)).rejects.toMatchObject({
      failure: { reason: "This scope holds the most entries it can. Remove one first." },
    });
  });

  it("refuses a widening that adds more entries than one change can", async () => {
    const entries = Array.from({ length: 20 }, (_, at) => `org:org${at}`);
    const widen = intent("scope.widen", { scope: "Own", entries });

    await expect(checkScopeLockout([widen], session)).rejects.toMatchObject({
      failure: { reason: "Add at most 19 entries in one change." },
    });
  });

  it("answers a freeze with the bunker's name, so the owner confirms it", async () => {
    const freeze = intent("scope.setLock", { scope: "Own", lock: "frozen" });

    await expect(checkScopeLockout([freeze], session)).resolves.toMatchObject({
      bunker: "Savings",
      outcome: { kind: "oneWay", lost: ["Change its scope in any way."] },
    });
  });

  it("answers nothing for a change that a later text can undo", async () => {
    const block = intent("scope.story.blockAction", {
      scope: "Own",
      action: "ore.com/stake.delegate@^1",
    });

    await expect(checkScopeLockout([block], session)).resolves.toBeNull();
  });

  it("refuses a change of the own rules while the bunker follows another scope", async () => {
    calls.readScope.mockResolvedValue({ ...scope, follows: "Followed" });
    const allow = intent("scope.story.allowPublisher", { scope: "Own", organization: "ore.com" });

    await expect(checkScopeLockout([allow], session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("This bunker follows the scope at Followed") },
    });
  });

  it("says what a new wait costs, and refuses one that no schedule outlives", async () => {
    calls.readOwnGuardState.mockResolvedValue({
      scope: "Own",
      vault: "Vault",
      config: "Config",
      stored: { caps: [], unlisted: "unlimited", timingCount: 0, timings: [] },
      counterExists: true,
    });
    const wait = (seconds: number) =>
      intent("guard.delayAction", {
        scope: "Own",
        authority: "Vault",
        wallet: "Vault",
        organization: "solana.org",
        action: "labels.add",
        major: "1",
        delaySeconds: String(seconds),
      });

    const { notes } = await checkScopeText([wait(3600)], session);
    expect(notes?.lines).toContainEqual(
      expect.stringMatching(/will then wait 1 hour: you schedule it/)
    );
    await expect(checkScopeText([wait(30 * 24 * 3600)], session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("shorter than 30 days") },
    });
  }, 30_000);

  it("leaves the scope of another bunker alone", async () => {
    const narrow = intent("scope.narrow", { scope: "Other", remove: ["org:solana.org"] });

    await expect(checkScopeLockout([narrow], session)).resolves.toBeNull();
    expect(calls.readScope).not.toHaveBeenCalled();
  });
});
