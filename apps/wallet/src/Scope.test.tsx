// @vitest-environment jsdom

import { act, cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GoverningScope } from "@/devnet/governing-scope";
import type { ScopeView } from "@/devnet/scope";
import type { DelayedEdit, PendingChange } from "@/devnet/scope-change";
import type { ReadLimit } from "@/devnet/scope-limits";
import { STAKE, SWAP, TRANSFER } from "@/test/catalog";
import { renderScopePage, reviewStory, STORY_BOX, tellStory } from "@/test/scope-page";
import { OWN_SCOPE } from "@/test/scope-view";

const OTHER = "0ther1111111111111111111111111111111111111";

const state = vi.hoisted(() => ({
  governing: { kind: "loading" } as unknown,
  pending: null as unknown,
  waiting: null as unknown,
  limits: new Map<string, unknown[]>(),
  plan: vi.fn(),
  retry: vi.fn(),
}));

vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: {
      address: "Vector",
      // biome-ignore lint/security/noSecrets: a public devnet address.
      vault: "6cuXPRvrzWe27jcc8UJs48oHmvBMjRDYY3AZhucYxSHy",
      index: 0,
      scope: { kind: "own", address: "Scope" },
    },
    wallets: [],
  }),
}));
vi.mock("@/devnet/governing-scope", () => ({ useGoverningScope: () => state.governing }));
vi.mock("@/devnet/catalog", async () => {
  const { CATALOG } = await import("@/test/catalog");
  return { useCatalog: () => ({ data: CATALOG }) };
});
vi.mock("@/devnet/scope-limits", () => ({
  readEntryLimits: async (rule: string) => state.limits.get(rule) ?? [],
  limitTexts: async () => [],
}));
vi.mock("@/devnet/queries", async (original) => ({
  ...(await original<typeof import("@/devnet/queries")>()),
  useRentExemption: () => ({ data: 3_000_000n }),
}));
vi.mock("@/devnet/scope-change", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-change")>()),
  usePendingChange: () => state.pending,
  delayedEditOf: () => state.waiting,
}));
vi.mock("@/devnet/scope-guard", () => ({
  readGuardTexts: async () => ["At most 5 SOL leaves in 60 seconds."],
}));
vi.mock("@/devnet/guard-coverage", () => ({ unguardedIntentsOf: async () => [] }));
vi.mock("@/devnet/guard-lockout", async (original) => ({
  ...(await original<typeof import("@/devnet/guard-lockout")>()),
  useOwnGuard: () => ({ data: undefined }),
}));
vi.mock("@/devnet/version-age", async (original) => ({
  ...(await original<typeof import("@/devnet/version-age")>()),
  useSlotTime: () => ({ secondsPerSlot: 0.2 }),
}));
vi.mock("@/devnet/scope-edit", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-edit")>()),
  planScopeAction: (...input: unknown[]) => state.plan(...input),
}));
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

const own = (scope: Partial<ScopeView> = {}): GoverningScope => ({
  kind: "own",
  own: { ...OWN_SCOPE, ...scope },
});

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));

/// The edits of the text that the page asked the service to plan last.
const plannedEdits = () => state.plan.mock.calls.at(-1)?.[1]?.edits;

const section = (name: string) => within(screen.getByRole("region", { name }));

beforeEach(() => {
  state.governing = own();
  state.pending = null;
  state.waiting = null;
  state.limits = new Map();
  state.plan.mockReset();
  state.plan.mockReturnValue(new Promise(() => undefined));
});

afterEach(cleanup);

describe("the readable state of the scope page", () => {
  it("reads a default scope as everything from its publisher", async () => {
    renderScopePage();
    await settle();

    const allowed = section("What this bunker can do");
    expect(allowed.getByText("Everything from solana.org")).toBeTruthy();
    expect(allowed.getByText(/5 actions today/)).toBeTruthy();
    expect(section("Who it can pay").getByText("Anyone.")).toBeTruthy();
    expect(section("How much can leave").getByText("No limit on each send.")).toBeTruthy();
  });

  it("lists a restriction in plain words, and its removal waits for the delay", async () => {
    const rule = `interface:${TRANSFER}@^1`;
    const raw = {
      input: new Uint8Array(32),
      value: new Uint8Array(32),
      op: 5,
      baseType: 12,
      array: false,
    };
    state.governing = own({
      loosenDelayHours: 24,
      restrictions: [{ rule, limits: [raw], entry: new Uint8Array(408) }],
    });
    state.limits = new Map([[rule, [{ name: "to", operator: 5, value: null }]]]);
    renderScopePage();
    await settle();

    const refused = within(await screen.findByRole("region", { name: "What this bunker refuses" }));
    expect(refused.getByText("Sends go only to your contacts")).toBeTruthy();
    expect(section("Who it can pay").getByText(/it pays only your contacts/)).toBeTruthy();

    fireEvent.click(refused.getByRole("button", { name: "Remove Sends go only to your contacts" }));
    expect(screen.getByText(/It waits 24 hours/)).toBeTruthy();
  });

  it("reads a custom scope with its limits in plain words", async () => {
    const rule = `interface:${TRANSFER}@^1`;
    state.governing = own({
      rules: [
        { rule, limits: [] },
        { rule: `interface:${SWAP}@^1`, limits: [] },
      ],
    });
    const limits: ReadLimit[] = [{ name: "to", operator: 5, value: null }];
    state.limits = new Map([[rule, limits]]);
    renderScopePage();
    await settle();

    expect(screen.getByText("Send … to …, from any provider")).toBeTruthy();
    expect(screen.getByText("Only to your contacts.")).toBeTruthy();
    expect(section("Who it can pay").getByText(/^Only your contacts \(1\)/)).toBeTruthy();
  });

  it("says that the bunker can do nothing under an empty scope", async () => {
    state.governing = own({ rules: [] });
    renderScopePage();
    await settle();

    expect(screen.getByText(/This bunker can do nothing/)).toBeTruthy();
  });

  it("shows a followed scope read only, with who can change it", async () => {
    const followed: ScopeView = {
      ...OWN_SCOPE,
      address: "Followed",
      authority: OTHER,
      rules: [{ rule: `interface:${STAKE}@^1`, limits: [] }],
    };
    state.governing = {
      kind: "followed",
      own: { ...OWN_SCOPE, follows: "Followed" },
      followed,
    } satisfies GoverningScope;
    renderScopePage();
    await settle();

    expect(screen.getByText("Stake … SOL with …, from any provider")).toBeTruthy();
    expect(screen.getByText(/follows the scope at/)).toBeTruthy();
    expect(screen.getByText(/can change that scope/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Remove / })).toBeNull();
  });

  it("names the key that controls the scope and disables every change", async () => {
    state.governing = own({ authority: OTHER });
    renderScopePage();
    await settle();

    expect(screen.getAllByText(/Set by/).length).toBeGreaterThan(0);
    expect((screen.getByLabelText(STORY_BOX) as HTMLInputElement).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: /^Remove / })).toBeNull();
    expect(screen.queryByRole("button", { name: "Allow…" })).toBeNull();
  });

  it("shows the caps of a guarded scope", async () => {
    state.governing = own({ guards: [{ program: "Guard", config: "Config" }] });
    renderScopePage();
    await settle();

    expect(await screen.findByText("At most 5 SOL leaves in 60 seconds.")).toBeTruthy();
  });

  it("offers a retry when the scope does not load", () => {
    state.governing = { kind: "failed", error: new Error("devnet is down"), retry: state.retry };
    renderScopePage();

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(screen.getByText(/devnet is down/)).toBeTruthy();
    expect(state.retry).toHaveBeenCalledOnce();
  });
});

describe("the stories of the scope page", () => {
  it("suggests the publishers for a blank and plans the widen of the one picked", async () => {
    renderScopePage();
    await settle();
    tellStory("allow everything from ");

    fireEvent.click(screen.getByRole("option", { name: /ore\.com/ }));
    expect((screen.getByLabelText(STORY_BOX) as HTMLInputElement).value).toBe(
      "allow everything from ore.com "
    );
    expect(screen.getByText(/any action that ore.com publishes/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Review this change" }));
    expect(screen.getByText(/Holds 0.003 SOL, which you get back when you remove it/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Review and sign" }));

    expect(plannedEdits()).toEqual([
      { kind: "story", story: "allowPublisher", value: "ore.com", entry: "org:ore.com" },
    ]);
  });

  it("limits sends to the contacts from the pay section, and keeps every other action", async () => {
    renderScopePage();
    await settle();

    fireEvent.click(
      section("Who it can pay").getByRole("button", { name: "Only send to my contacts" })
    );

    expect(screen.getByText(/pays only your contacts \(1\)/)).toBeTruthy();
    expect(screen.getByText(/Every other action stays allowed/)).toBeTruthy();
    expect(screen.queryByText(/It stops/)).toBeNull();
  });

  it("warns that a bunker without contacts cannot send", async () => {
    renderScopePage({ book: [] });
    await settle();
    tellStory("only send to my contacts");

    expect(screen.getByText(/no contacts yet/)).toBeTruthy();
  });

  it("explains a goal that is not possible yet", async () => {
    renderScopePage();
    await settle();
    tellStory("timelock my sends");

    expect(screen.getByText(/Not possible yet: delay one action/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Review this change" })).toBeNull();
  });
});

describe("the safety settings", () => {
  it("shows each value, and sets a wait that applies now and can change later", async () => {
    renderScopePage();
    await settle();
    const timing = section("When changes take effect");

    expect(timing.getByText("For at most 5 minutes")).toBeTruthy();
    fireEvent.click(timing.getByRole("button", { name: "Change wait before allowing more" }));
    fireEvent.change(timing.getByLabelText("Hours"), { target: { value: "24" } });
    fireEvent.click(timing.getByRole("button", { name: "Wait 24 hours before allowing more" }));

    expect(screen.getByText(/two signatures, 24 hours apart/)).toBeTruthy();
    expect(
      screen.getByText(/Applies as soon as you sign. You can change this later./)
    ).toBeTruthy();
  });

  it("holds a shorter wait for new versions for the delay", async () => {
    state.governing = own({ loosenDelayHours: 24, minimumVersionAgeSeconds: 259_200n });
    renderScopePage();
    await settle();
    const timing = section("When changes take effect");

    fireEvent.click(timing.getByRole("button", { name: "Change wait for new versions" }));
    fireEvent.change(timing.getByLabelText("Days"), { target: { value: "1" } });
    fireEvent.click(timing.getByRole("button", { name: "Wait 1 days before using new versions" }));

    expect(screen.getByText(/Signing starts this change. It waits 24 hours/)).toBeTruthy();
  });

  it("says that a freeze cannot be undone", async () => {
    renderScopePage();
    await settle();
    const control = section("Who controls this");

    fireEvent.click(control.getByText("Control, following and the lock"));
    fireEvent.click(control.getByRole("button", { name: "Change lock" }));
    fireEvent.click(control.getByRole("button", { name: "Freeze this bunker" }));

    expect(screen.getByText(/This cannot be undone/)).toBeTruthy();
    expect(screen.getByText(/nothing about what this bunker can do changes again/)).toBeTruthy();
    expect(screen.queryByText(/A frozen scope never changes again/)).toBeNull();
  });

  it("refuses a removal after which the bunker could never move its funds", async () => {
    renderScopePage();
    await settle();

    fireEvent.click(screen.getByRole("button", { name: "Remove Everything from solana.org" }));

    expect(screen.getByText(/The funds would stay in the vault for ever/)).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "Review and sign" }) as HTMLButtonElement).disabled
    ).toBe(true);
  });

  it("shows a waiting change at the top and cancels it", async () => {
    state.governing = own({ loosenDelayHours: 24 });
    state.pending = { digest: "d", recordedAt: Date.now() / 1000 } satisfies PendingChange;
    state.waiting = { kind: "widen", add: ["org:ore.com"] } satisfies DelayedEdit;
    renderScopePage();
    await settle();

    expect(screen.getByText("A change is waiting")).toBeTruthy();
    expect(section("Publishers").getByText(/Allowed after/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel the change" }));

    expect(plannedEdits()).toEqual([{ kind: "cancelChange" }]);
  });
});

describe("the publishers", () => {
  it("lists a publisher that the scope lacks and allows it with one signed change", async () => {
    renderScopePage();
    await settle();
    const publishers = section("Publishers");

    expect(publishers.getAllByText("Not allowed")).toHaveLength(2);
    expect(publishers.getByText(/not available in United States/)).toBeTruthy();
    fireEvent.click(publishers.getAllByRole("button", { name: "Allow…" })[1] as HTMLElement);
    expect(screen.getByText(/any action that ore.com publishes, now or later/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Review and sign" }));

    expect(plannedEdits()).toEqual([
      { kind: "story", story: "allowPublisher", value: "ore.com", entry: "org:ore.com" },
    ]);
  });

  it("finds an action by its plain words in the search", async () => {
    renderScopePage();
    await settle();

    fireEvent.change(screen.getByLabelText("Allow more"), { target: { value: "stake" } });

    expect(screen.getByRole("button", { name: "Allow Stake … SOL with …" })).toBeTruthy();
  });

  it("allows one provider's action from the story box", async () => {
    renderScopePage();
    await settle();
    reviewStory("allow just stakeProgram.delegate");

    expect(plannedEdits()).toEqual([
      {
        kind: "story",
        story: "allowProvider",
        value: "ore.com/stakeProgram.delegate@1.2.0",
        entry: "impl:ore.com/stakeProgram.delegate@1.2.0",
      },
    ]);
  });
});
