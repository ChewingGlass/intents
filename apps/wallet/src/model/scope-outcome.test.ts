import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it } from "vitest";

import { CATALOG, SWAP, TRANSFER } from "@/test/catalog";
import type { BookEntry } from "./recipients";
import { classifyScopeText, type ScopeBefore } from "./scope-outcome";
import type { ScopeState } from "./scope-state";
import type { HeldScope } from "./send-limits";

const OWN = { scope: "Own", vault: "Vault" };
const PUBLISHER = { rule: "org:solana.org", limits: [] };
const SENDS = { rule: `interface:${TRANSFER}@^1`, limits: [] };
const LABELED = "Labe1ed1111111111111111111111111111111111111";
const FOLLOWED = "Followed11111111111111111111111111111111111";
const CONTROLLER = "Controller111111111111111111111111111111111";

const stateOf = (overrides: Partial<ScopeState> = {}): ScopeState => ({
  lock: "editable",
  authority: OWN.vault,
  follows: null,
  loosenDelayHours: 0,
  allows: [PUBLISHER],
  restrictions: [],
  guards: [],
  ...overrides,
});

const bunker = (
  state = stateOf(),
  book: BookEntry[] = [],
  followed: ReadonlyMap<string, HeldScope> = new Map()
): ScopeBefore => ({ own: OWN, state, book, followed });

const WALLET_LABEL: BookEntry = { address: LABELED, kind: "wallet" };

const intent = (name: string, inputs: Record<string, unknown> = {}): IntentRequest => ({
  interface: `solana.org/${name}@^1`,
  implementation: `solana.org/intents.${name}@^1`,
  inputs: { scope: OWN.scope, authority: OWN.vault, ...inputs },
});

const classify = (scope: ScopeBefore, ...intents: IntentRequest[]) =>
  classifyScopeText(scope, intents, CATALOG);

const freeze = intent("scope.setLock", { lock: "frozen" });
const labeledOnly = intent("scope.story.sendToLabeled", { actions: [`${TRANSFER}@^1 to`] });

describe("a text that does not change the own scope", () => {
  it("is not classified", () => {
    expect(classify(bunker(), { ...intent("token.transfer"), inputs: { to: LABELED } })).toBeNull();
    expect(
      classify(bunker(), intent("scope.setLock", { scope: "Other", lock: "frozen" }))
    ).toBeNull();
  });
});

describe("a reversible change", () => {
  it("adds a rule while the scope can change", () => {
    expect(classify(bunker(), intent("scope.widen", { entries: ["org:chewing.glass"] }))).toEqual({
      kind: "reversible",
      still: [
        { label: "Can still send", answer: "yes, to anyone" },
        { label: "Can still change its scope", answer: "yes" },
      ],
    });
  });

  it("blocks the widen while a narrow can remove the block again", () => {
    const blocked = classify(
      bunker(),
      intent("scope.story.blockAction", { action: "solana.org/scope.widen@^1" })
    );

    expect(blocked?.kind).toBe("reversible");
  });

  it("turns the guard on with each guard rule, and adds no other guard", () => {
    for (const name of [
      "limitOutflow",
      "blockUnlistedTokens",
      "allowUnlistedTokens",
      "delayAction",
    ])
      expect(classify(bunker(), intent(`guard.${name}`))?.kind).toBe("reversible");
  });

  it("adds a guard to a scope that can still remove it", () => {
    expect(classify(bunker(), intent("scope.addGuard", { program: "Guard" }))?.kind).toBe(
      "reversible"
    );
  });
});

describe("a one-way change", () => {
  it("locks the scope to allow less only", () => {
    expect(classify(bunker(), intent("scope.setLock", { lock: "narrowOnly" }))).toMatchObject({
      kind: "oneWay",
      lost: ["Allow more than its scope allows now, or remove a limit."],
      still: [
        { label: "Can still send", answer: "yes, to anyone" },
        { label: "Can still change its scope", answer: "only to allow less" },
      ],
      handovers: [],
    });
  });

  it("freezes the scope", () => {
    expect(classify(bunker(), freeze)).toMatchObject({
      kind: "oneWay",
      lost: ["Change its scope in any way."],
      still: [
        { label: "Can still send", answer: "yes, to anyone" },
        { label: "Can still change its scope", answer: "no" },
      ],
    });
  });

  it("gives control to another address, also when the handover waits for the delay", () => {
    const giveControl = intent("scope.setAuthority", { newAuthority: CONTROLLER });
    const expected = {
      kind: "oneWay",
      lost: ["Change its own scope. Only the address that gets control can."],
      handovers: [{ kind: "authority", address: CONTROLLER }],
    };

    expect(classify(bunker(), giveControl)).toMatchObject(expected);
    expect(classify(bunker(stateOf({ loosenDelayHours: 24 })), giveControl)).toMatchObject(
      expected
    );
  });

  it("follows another scope, and reads what that scope allows", () => {
    const followed = new Map([[FOLLOWED, { allows: [SENDS], restrictions: [] }]]);
    const follow = intent("scope.follow", { follows: FOLLOWED });

    expect(classify(bunker(stateOf(), [], followed), follow)).toMatchObject({
      kind: "oneWay",
      lost: [
        "Do anything that the followed scope does not allow, withdrawals included.",
        "Stop following that scope, unless that scope allows it.",
      ],
      still: [
        { label: "Can still send", answer: "yes, to anyone" },
        { label: "Can still change its scope", answer: "only as the followed scope allows" },
      ],
      handovers: [{ kind: "follow", address: FOLLOWED }],
    });
    expect(classify(bunker(), follow)).toMatchObject({
      still: [
        { answer: "as the followed scope allows" },
        { answer: "only as the followed scope allows" },
      ],
    });
  });

  it("removes the rule that lets the scope change and keeps the sends", () => {
    const narrow = intent("scope.narrow", { remove: ["org:solana.org"] });
    const widen = intent("scope.widen", { entries: [`interface:${TRANSFER}@^1`] });

    expect(classify(bunker(), widen, narrow)).toMatchObject({
      kind: "oneWay",
      lost: ["Change its scope in any way.", "Allow org:solana.org again."],
      still: [{ answer: "yes, to anyone" }, { answer: "no" }],
    });
  });

  it("narrows a scope that can only allow less", () => {
    const locked = bunker(stateOf({ lock: "narrowOnly", allows: [PUBLISHER, SENDS] }));

    expect(classify(locked, intent("scope.narrow", { remove: [SENDS.rule] }))).toMatchObject({
      kind: "oneWay",
      lost: [`Allow ${SENDS.rule} again.`],
    });
  });

  it("changes the guard of a scope that can only allow less", () => {
    const locked = bunker(stateOf({ lock: "narrowOnly", guards: [SCOPE_GUARD_PROGRAM] }));

    expect(classify(locked, intent("guard.limitOutflow", { amount: "1" }))).toMatchObject({
      kind: "oneWay",
      lost: ["Raise or remove the spending cap."],
    });
  });

  it("turns the guard on with a first cap on a scope that can only allow less", () => {
    const locked = bunker(stateOf({ lock: "narrowOnly" }));

    expect(classify(locked, intent("guard.limitOutflow", { amount: "1" }))).toMatchObject({
      kind: "oneWay",
      lost: ["Remove the spending cap.", "Raise or remove the spending cap."],
    });
  });

  it("adds a guard and freezes the scope in one text", () => {
    expect(
      classify(bunker(), intent("scope.addGuard", { program: "Guard" }), freeze)
    ).toMatchObject({
      kind: "oneWay",
      lost: ["Change its scope in any way.", "Remove the spending cap."],
    });
  });

  it("limits sends to labeled addresses and freezes a bunker that has a label", () => {
    const sends = bunker(stateOf({ allows: [SENDS] }), [WALLET_LABEL]);

    expect(classify(sends, labeledOnly, freeze)).toMatchObject({
      kind: "oneWay",
      still: [{ answer: "only to its labeled addresses" }, { answer: "no" }],
    });
  });

  it("limits sends to labeled addresses and freezes a bunker that can still add a label", () => {
    expect(classify(bunker(), labeledOnly, freeze)?.kind).toBe("oneWay");
  });
});

describe("a stranding change", () => {
  const strands = (outcome: ReturnType<typeof classify>, words: RegExp) => {
    expect(outcome?.kind).toBe("stranding");
    expect(outcome?.kind === "stranding" ? outcome.reason : "").toMatch(words);
  };

  it("limits sends to labeled addresses and freezes a bunker with no labels that cannot add one", () => {
    strands(
      classify(bunker(stateOf({ allows: [SENDS] })), labeledOnly, freeze),
      /no labeled addresses/
    );
  });

  it("limits sends to labeled addresses and freezes a fresh bunker, whose book holds itself and its scope", () => {
    const book = [
      { address: OWN.vault, kind: "wallet" },
      { address: OWN.scope, kind: "scope" },
    ];
    const opened = bunker(stateOf({ allows: [SENDS] }), book);
    const labelScope = (kinds: string[]) => ({
      interface: "solana.org/labels.add@^1",
      implementation: "solana.org/intents.labels.add@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED], labels: ["other"], kinds },
    });

    strands(classify(opened, labeledOnly, freeze), /no labeled addresses/);
    strands(classify(opened, labelScope(["scope"]), labeledOnly, freeze), /no labeled addresses/);
    expect(classify(opened, labelScope(["wallet"]), labeledOnly, freeze)?.kind).toBe("oneWay");
  });

  it("forgets the last label of a frozen bunker that sends only to labeled addresses", () => {
    const frozen = stateOf({
      lock: "frozen",
      allows: [SENDS],
      restrictions: [{ rule: SENDS.rule, limits: [{ name: "to", operator: 5, value: "wallet" }] }],
    });
    const forget = {
      interface: "solana.org/labels.remove@^1",
      implementation: "solana.org/intents.labels.remove@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED] },
    };

    strands(classify(bunker(frozen, [WALLET_LABEL]), forget), /no labeled addresses/);
  });

  it("gives the last wallet label of a frozen bunker another kind, which leaves no recipient", () => {
    const frozen = stateOf({
      lock: "frozen",
      allows: [SENDS],
      restrictions: [{ rule: SENDS.rule, limits: [{ name: "to", operator: 5, value: "wallet" }] }],
    });
    const rekind = (kind: string) => ({
      interface: "solana.org/labels.add@^1",
      implementation: "solana.org/intents.labels.add@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED], labels: ["Bob"], kinds: [kind] },
    });

    strands(classify(bunker(frozen, [WALLET_LABEL]), rekind("mint")), /no labeled addresses/);
    expect(classify(bunker(frozen, [WALLET_LABEL]), rekind("wallet"))?.kind).not.toBe("stranding");
  });

  it("counts the entries of the kind that a frozen label book limit names, and never a multisig", () => {
    const limitedTo = (value: string) =>
      stateOf({
        lock: "frozen",
        allows: [SENDS],
        restrictions: [{ rule: SENDS.rule, limits: [{ name: "to", operator: 5, value }] }],
      });
    const multisig = [{ address: LABELED, kind: "multisig" }];
    const touch = {
      interface: "solana.org/labels.add@^1",
      implementation: "solana.org/intents.labels.add@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED], labels: ["Team"], kinds: ["multisig"] },
    };

    strands(classify(bunker(limitedTo("wallet"), multisig), touch), /no labeled addresses/);
    strands(classify(bunker(limitedTo("multisig"), multisig), touch), /no labeled addresses/);
  });

  it("finds no send when two label book limits on the recipient name different kinds", () => {
    const toKind = (kind: string) => ({ name: "to", operator: 5, value: kind });
    const book: BookEntry[] = [WALLET_LABEL, { address: "Team", kind: "multisig" }];
    const allowsMultisig = stateOf({
      allows: [
        { rule: SENDS.rule, limits: [toKind("multisig")] },
        { rule: "interface:solana.org/labels.add@^1", limits: [] },
      ],
    });
    strands(classify(bunker(allowsMultisig, book), labeledOnly, freeze), /no action|no labeled/);

    const restricted = (kinds: string[][]) =>
      stateOf({
        lock: "frozen",
        allows: [SENDS],
        restrictions: kinds.map((limits) => ({ rule: SENDS.rule, limits: limits.map(toKind) })),
      });
    const touch = {
      interface: "solana.org/labels.add@^1",
      implementation: "solana.org/intents.labels.add@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED], labels: ["Bob"], kinds: ["wallet"] },
    };
    strands(
      classify(bunker(restricted([["wallet"], ["mint"]]), book), touch),
      /no action|no labeled/
    );
    strands(
      classify(bunker(restricted([["wallet", "mint"]]), book), touch),
      /no action|no labeled/
    );
    expect(classify(bunker(restricted([["wallet"], ["wallet"]]), book), touch)?.kind).not.toBe(
      "stranding"
    );
  });

  it("combines an == limit with the other limits on its input", () => {
    const fixedTo = { rule: SENDS.rule, limits: [{ name: "to", operator: 0, value: "Alice" }] };
    const restricted = (limits: { name: string; operator: number; value: string }[]) =>
      stateOf({ lock: "frozen", allows: [fixedTo], restrictions: [{ rule: SENDS.rule, limits }] });
    const touch = {
      interface: "solana.org/labels.add@^1",
      implementation: "solana.org/intents.labels.add@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED], labels: ["Bob"], kinds: ["wallet"] },
    };
    const toBob = [{ name: "to", operator: 0, value: "Bob" }];
    const toWallet = [{ name: "to", operator: 5, value: "wallet" }];

    strands(classify(bunker(restricted(toBob), []), touch), /no action/);
    strands(classify(bunker(restricted(toWallet), []), touch), /no labeled/);
    const alice: BookEntry = { address: "Alice", kind: "wallet" };
    expect(classify(bunker(restricted(toWallet), [alice]), touch)?.kind).not.toBe("stranding");
  });

  it("reads the vault's own entry for a label book limit on the sender", () => {
    const fromKind = (kind: string) =>
      stateOf({
        lock: "frozen",
        allows: [SENDS],
        restrictions: [{ rule: SENDS.rule, limits: [{ name: "from", operator: 5, value: kind }] }],
      });
    const opened: BookEntry[] = [
      { address: OWN.vault, kind: "wallet" },
      { address: OWN.scope, kind: "scope" },
    ];
    const touch = {
      interface: "solana.org/labels.add@^1",
      implementation: "solana.org/intents.labels.add@^1",
      inputs: { owner: OWN.vault, addresses: [LABELED], labels: ["Bob"], kinds: ["wallet"] },
    };

    strands(classify(bunker(fromKind("scope"), opened), touch), /no labeled/);
    expect(classify(bunker(fromKind("wallet"), opened), touch)?.kind).not.toBe("stranding");
  });

  it("blocks every send and freezes the scope", () => {
    const block = intent("scope.story.blockAction", { action: `${TRANSFER}@^1` });
    const sends = bunker(
      stateOf({ allows: [SENDS, { rule: `interface:${SWAP}@^1`, limits: [] }] })
    );

    strands(classify(sends, block, freeze), /no action/);
  });

  it("denies the publisher of every send and of every change of the scope", () => {
    strands(
      classify(bunker(), intent("scope.widen", { entries: ["deny:org:solana.org"] })),
      /no action/
    );
  });

  it("bounds every send to zero and locks the scope to allow less", () => {
    const zero = intent("scope.widen", {
      entries: [`limit:interface:${TRANSFER}@^1 where amount <= 0`],
    });
    const sends = bunker(stateOf({ allows: [SENDS, PUBLISHER] }));
    const narrowOnly = intent("scope.setLock", { lock: "narrowOnly" });
    const removeAll = intent("scope.narrow", { remove: ["org:solana.org"] });

    strands(classify(sends, zero, removeAll, narrowOnly), /no action/);
  });

  it("does not count a rule that the delay holds back", () => {
    const delayed = bunker(stateOf({ loosenDelayHours: 24 }));
    const widen = intent("scope.widen", { entries: [`interface:${TRANSFER}@^1`] });

    strands(
      classify(delayed, widen, intent("scope.narrow", { remove: ["org:solana.org"] })),
      /no action/
    );
  });

  it("refuses a change that the wallet does not know", () => {
    strands(classify(bunker(), intent("scope.setSomethingNew")), /does not know/);
  });
});
