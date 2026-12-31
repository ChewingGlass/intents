// @vitest-environment jsdom

import { IMPLEMENTATION_DOCUMENTS } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { act, cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GoverningScope } from "@/devnet/governing-scope";
import type { ScopeView } from "@/devnet/scope";
import type { PendingChange, WaitingChange } from "@/devnet/scope-change";
import type { ReadLimit } from "@/devnet/scope-limits";
import { STAKE, SWAP, TRANSFER } from "@/test/catalog";
import { barText, renderScopePage, SCOPE_BAR, typeInBar } from "@/test/scope-page";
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
  useHistory: () => ({ data: undefined }),
  useDebounced: <T,>(value: T) => value,
}));
vi.mock("@/devnet/scope-change", async (original) => ({
  ...(await original<typeof import("@/devnet/scope-change")>()),
  usePendingChange: () => state.pending,
  waitingChangeOf: () => state.waiting,
}));
vi.mock("@/devnet/verifier", () => ({}));
vi.mock("@/devnet/command-service", async () => ({
  commandService: (await import("@intents/command/test/service")).testCommandService,
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: (...input: unknown[]) => state.plan(...input),
  signPlanned: vi.fn(),
  run: vi.fn(),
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
vi.mock("@/Shell", () => ({
  Page: (props: { children: React.ReactNode }) => <div>{props.children}</div>,
}));

const own = (scope: Partial<ScopeView> = {}): GoverningScope => ({
  kind: "own",
  own: { ...OWN_SCOPE, ...scope },
});

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));

/// The intents of the text that the page asked the service to plan last, without their signers.
const plannedIntents = () =>
  (state.plan.mock.calls.at(-1)?.[0] as { interface: string; inputs: object }[] | undefined)?.map(
    (intent) => ({ interface: intent.interface, inputs: intent.inputs })
  );

const section = (name: string) => within(screen.getByRole("region", { name }));

beforeEach(() => {
  resetService(IMPLEMENTATION_DOCUMENTS);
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
    await screen.findByRole("region", { name: "How much can leave" });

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
      restrictions: [{ rule, limits: [raw], entry: new Uint8Array(536) }],
    });
    state.limits = new Map([[rule, [{ name: "to", operator: 5, value: null }]]]);
    renderScopePage();
    await settle();

    const refused = within(await screen.findByRole("region", { name: "What this bunker refuses" }));
    expect(refused.getByText("Sends go only to labeled addresses")).toBeTruthy();
    expect(section("Who it can pay").getByText(/it pays only your labeled addresses/)).toBeTruthy();

    fireEvent.click(
      refused.getByRole("button", { name: "Remove Sends go only to labeled addresses" })
    );
    expect(barText()).toMatch(/^narrow scope remove "limit:interface:/);
  });

  it("offers to limit a send of any label to wallet labels", async () => {
    const rule = `interface:${TRANSFER}@^1`;
    const raw = {
      input: new Uint8Array(32),
      value: new Uint8Array(32),
      op: 5,
      baseType: 12,
      array: false,
    };
    state.governing = own({ restrictions: [{ rule, limits: [raw], entry: new Uint8Array(536) }] });
    state.limits = new Map([[rule, [{ name: "to", operator: 5, value: null }]]]);
    renderScopePage();
    await settle();

    const pay = section("Who it can pay");
    expect(
      pay.getByText("A send can go to any label, the bunker's own scope included.")
    ).toBeTruthy();
    fireEvent.click(pay.getByRole("button", { name: "Only allow sends to wallet labels" }));
    expect(barText()).toBe("only allow sends to labeled addresses");
  });

  it("makes no offer for a scope whose sends go only to wallet labels", async () => {
    const rule = `interface:${TRANSFER}@^1`;
    const raw = {
      input: new Uint8Array(32),
      value: new Uint8Array(32),
      op: 5,
      baseType: 12,
      array: false,
    };
    state.governing = own({ restrictions: [{ rule, limits: [raw], entry: new Uint8Array(536) }] });
    state.limits = new Map([[rule, [{ name: "to", operator: 5, value: "wallet" }]]]);
    renderScopePage();
    await settle();

    expect(
      section("Who it can pay").queryByRole("button", { name: "Only allow sends to wallet labels" })
    ).toBeNull();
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
    expect(screen.getByText("Only to your labeled addresses.")).toBeTruthy();
    expect(section("Who it can pay").getByText(/^Only your labeled addresses \(1\)/)).toBeTruthy();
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
    expect(
      section("What this bunker can do").queryByRole("button", { name: /^Remove / })
    ).toBeNull();
  });

  it("names the key that controls the scope and disables every change", async () => {
    state.governing = own({ authority: OTHER });
    renderScopePage();
    await settle();

    expect(screen.getByText(/controls this scope\. Only that key can change/)).toBeTruthy();
    expect(screen.queryByRole("combobox", { name: SCOPE_BAR })).toBeNull();
    expect(
      section("What this bunker can do").queryByRole("button", { name: /^Remove / })
    ).toBeNull();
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

describe("the scope page's bar", () => {
  it("offers only the actions that change this bunker's scope, each from its published phrase", async () => {
    renderScopePage();
    await settle();
    expect(screen.getByRole("button", { name: "Allow everything from …" })).toBeTruthy();

    typeInBar("send");
    expect(screen.queryAllByRole("option")).toHaveLength(0);
    typeInBar("allow everything from ");
    expect(screen.getAllByRole("option").map((row) => row.textContent)).toEqual(
      expect.arrayContaining([expect.stringMatching(/^ore\.com/)])
    );
  });

  it("plans a story as a published intent on this bunker's own scope", async () => {
    renderScopePage();
    await settle();
    typeInBar("allow everything from ore.com");
    await settle();

    expect(plannedIntents()).toEqual([
      {
        interface: expect.stringMatching(/^solana\.org\/scope\.story\.allowPublisher@/),
        inputs: expect.objectContaining({ scope: "Scope", organization: "ore.com" }),
      },
    ]);
  });

  it("starts only allow sends with the scope changes, so the bunker can still change its scope", async () => {
    renderScopePage();
    await settle();
    const ideas = screen.getByLabelText("Ideas");
    const first = within(ideas)
      .getAllByRole("button")
      .slice(0, 5)
      .map((chip) => chip.textContent);
    expect(first).toEqual([
      "Allow everything from …",
      "Only allow sends to labeled addresses",
      "Make new labels wait",
      "Limit sends to …",
      "Let at most … leave every …",
    ]);
    fireEvent.click(screen.getByRole("button", { name: "Only allow sends and scope changes" }));

    expect(barText()).toBe('only allow sends, "scope changes"');
  });

  it("keeps the plumbing actions out of the ideas", async () => {
    renderScopePage();
    await settle();
    const ideas = screen.getByLabelText("Ideas");
    const more = within(ideas).queryByRole("button", { name: /^More/ });
    if (more !== null) fireEvent.click(more);
    const chips = within(ideas)
      .getAllByRole("button")
      .map((chip) => chip.textContent ?? "");

    expect(chips.filter((chip) => /^Add …|guard counter|^Narrow|guard …/.test(chip))).toEqual([]);
  });

  it("explains a goal that is not possible yet", async () => {
    renderScopePage();
    await settle();
    typeInBar("ask for a second key");

    expect(screen.getByText(/Not possible yet: require a second key/)).toBeTruthy();
  });
});

describe("the buttons of the sections", () => {
  it("write the published action in the page's bar", async () => {
    renderScopePage();
    await settle();

    fireEvent.click(
      section("Who it can pay").getByRole("button", {
        name: "Only allow sends to labeled addresses",
      })
    );
    expect(barText()).toBe("only allow sends to labeled addresses");

    fireEvent.click(section("How much can leave").getByRole("button", { name: "Limit each send" }));
    expect(barText()).toBe("limit sends to ");

    const control = section("Who controls this");
    fireEvent.click(control.getByText("Control, following and the lock"));
    fireEvent.click(control.getByRole("button", { name: "Freeze this bunker" }));
    expect(barText()).toBe("freeze this bunker ");

    fireEvent.click(
      section("Publishers").getAllByRole("button", { name: "Allow…" })[1] as HTMLElement
    );
    expect(barText()).toBe("allow everything from ore.com");

    fireEvent.click(screen.getByRole("button", { name: "Remove Everything from solana.org" }));
    expect(barText()).toBe("narrow scope remove org:solana.org");
  });

  it("shows a waiting change at the top, and cancels it in the bar", async () => {
    state.governing = own({ loosenDelayHours: 24 });
    state.pending = { digest: "d", recordedAt: Date.now() / 1000 } satisfies PendingChange;
    state.waiting = {
      display: "Allow everything from ore.com",
      intents: [],
      added: ["org:ore.com"],
    } satisfies WaitingChange;
    renderScopePage();
    await settle();

    expect(screen.getByText("A change is waiting")).toBeTruthy();
    expect(screen.getByText("Allow everything from ore.com")).toBeTruthy();
    expect(section("Publishers").getByText(/Allowed after/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel the change" }));

    expect(barText()).toBe("cancel pending loosening ");
  });
});

describe("the safety settings", () => {
  it("shows each value", async () => {
    renderScopePage();
    await settle();
    const timing = section("When changes take effect");
    const messages = section("Signed messages");

    expect(messages.getByText("After 5 minutes")).toBeTruthy();
    expect(messages.getByRole("button", { name: "Change the expiry" })).toBeTruthy();
    expect(timing.queryByText(/expire/)).toBeNull();
    fireEvent.click(timing.getAllByRole("button", { name: "Change the wait" })[0] as HTMLElement);
    expect(barText()).toBe("wait before allowing more for ");
  });
});

describe("the publishers", () => {
  it("lists a publisher that the scope lacks", async () => {
    renderScopePage();
    await settle();
    const publishers = section("Publishers");

    expect(publishers.getAllByText("Not allowed")).toHaveLength(2);
    expect(publishers.getByText(/not available in United States/)).toBeTruthy();
  });

  it("finds an action by its plain words in the search, and writes its story in the bar", async () => {
    renderScopePage();
    await settle();

    fireEvent.change(screen.getByLabelText("Allow more"), { target: { value: "stake" } });
    fireEvent.click(screen.getByRole("button", { name: "Allow Stake … SOL with …" }));

    expect(barText()).toBe("allow any provider of stake.delegate");
  });
});
