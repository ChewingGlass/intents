// @vitest-environment jsdom
import type { IntentRequest } from "@intents/command/fill/prepare";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { checkScopeLockout, narrowProblem } from "./scope-lockout";
import type { Session } from "./session";

const calls = vi.hoisted(() => ({ readScope: vi.fn(), readOwnGuardState: vi.fn() }));
vi.mock("@/devnet/scope", () => ({ readScope: calls.readScope }));
vi.mock("@/devnet/guard-lockout", async (actual) => ({
  ...(await actual<typeof import("./guard-lockout")>()),
  readOwnGuardState: calls.readOwnGuardState,
}));

const session = {
  wallet: { vault: "Vault", scope: { kind: "own", address: "Own" } },
} as unknown as Session;
const scope = {
  loosenDelayHours: 0,
  follows: "Followed",
  rules: ["org:chewing.glass", "org:solana.org"].map((rule) => ({ rule, limits: [] })),
};
const WIDEN = "interface:solana.org/scope.widen@^1";
const removing = (...remove: string[]) => ({ remove, replace: [] });

const intent = (name: string, inputs: Record<string, unknown>) =>
  ({ interface: `solana.org/${name}@^1`, inputs }) as unknown as IntentRequest;

beforeEach(() => {
  calls.readScope.mockReset().mockResolvedValue(scope);
  calls.readOwnGuardState.mockReset().mockResolvedValue({
    scope: "Own",
    vault: "Vault",
    config: "Config",
    stored: null,
    counterExists: false,
  });
});

describe("a narrowing", () => {
  it("runs while a rule still permits a widening", () => {
    expect(narrowProblem(scope, [], removing("org:chewing.glass"))).toBeNull();
    expect(narrowProblem(scope, [WIDEN], removing("org:solana.org"))).toBeNull();
  });

  it("is refused when no rule permits a widening after it", () => {
    expect(narrowProblem(scope, [], removing("org:solana.org"))).toContain("ever changing");
  });

  it("does not count an added rule that a delay holds back", () => {
    const delayed = { ...scope, loosenDelayHours: 24 };

    expect(narrowProblem(delayed, [WIDEN], removing("org:solana.org"))).toContain("ever changing");
  });

  it("is refused when a replacement limits the last rule that permits a widening", () => {
    const replace = ["org:solana.org where amount <= 1"];

    expect(narrowProblem(scope, [], { remove: [], replace })).toContain("ever changing");
  });

  it("removes a restriction without counting it as a rule that permits a widening", () => {
    expect(narrowProblem(scope, [], removing("deny:interface:a.b/c@^1"))).toBeNull();
    expect(narrowProblem(scope, ["deny:org:ore.com"], removing("org:chewing.glass"))).toBeNull();
  });

  it("is refused without a rule and with a rule that the scope lacks", () => {
    expect(narrowProblem(scope, [], removing())).toContain("Name the rules");
    expect(narrowProblem(scope, [], removing("org:other"))).toContain("no rule org:other");
  });
});

describe("the check of a planned text", () => {
  it("reads no scope for a text that neither narrows nor guards", async () => {
    await checkScopeLockout([intent("token.transfer", {})], session);

    expect(calls.readScope).not.toHaveBeenCalled();
  });

  it("refuses a guard on the followed scope", async () => {
    await expect(
      checkScopeLockout([intent("scope.addGuard", { scope: "Followed" })], session)
    ).rejects.toMatchObject({ failure: { reason: expect.stringContaining("follows") } });
  });

  it("refuses a guard on the own scope until its config exists", async () => {
    await expect(
      checkScopeLockout([intent("scope.addGuard", { scope: "Own" })], session)
    ).rejects.toMatchObject({ failure: { reason: expect.stringContaining("guard") } });
    expect(calls.readOwnGuardState).toHaveBeenCalledWith("Own", "Vault");
  });

  it("refuses a restriction of the actions that change the list, from a widen or a block story", async () => {
    const widen = intent("scope.widen", { scope: "Own", entries: ["deny:org:solana.org"] });
    const block = intent("scope.story.blockAction", {
      scope: "Own",
      action: "solana.org/scope.narrow@^1",
    });

    for (const refused of [widen, block])
      await expect(checkScopeLockout([refused], session)).rejects.toMatchObject({
        failure: { reason: expect.stringContaining("ever changing") },
      });

    const other = intent("scope.story.blockAction", {
      scope: "Own",
      action: "ore.com/stake.delegate@^1",
    });
    await expect(checkScopeLockout([other], session)).resolves.toBeUndefined();
  });

  it("refuses the lockout and leaves the scope of another bunker alone", async () => {
    const narrow = (target: string) =>
      intent("scope.narrow", { scope: target, remove: ["org:solana.org"], replace: [] });

    await expect(checkScopeLockout([narrow("Own")], session)).rejects.toBeDefined();
    await expect(checkScopeLockout([narrow("Other")], session)).resolves.toBeUndefined();
  });
});
