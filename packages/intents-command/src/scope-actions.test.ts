// The actions that change the wallet's own scope: the wallet fills the scope, and each value of a
// closed set, such as a publisher, names one of its values. The cases include the text "only allow
// sends", which once listed a row for every keyword that the free text matched, and which now
// lists only the story that adds the tail "to labeled addresses".

import { beforeEach, describe, expect, it } from "vitest";

import { prepare } from "#/fill/prepare";
import { valuesPlacement } from "#/jump";
import type { NamedValue } from "#/model/named-values";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import { resetService, testCommandService } from "#/test/service";
import { VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";

const SCOPE = "Stake11111111111111111111111111111111111111";
const TRANSFER = "solana.org/token.transfer@^1";
const PAYMENT = "solana.org/token.payment@^1";

const NAMED = new Map<string, readonly NamedValue[]>([
  [
    "registry.organization",
    [
      { name: "chewing.glass", value: "chewing.glass", detail: "Tokens" },
      { name: "solana.org", value: "solana.org", detail: "Tokens, Staking" },
    ],
  ],
  [
    "registry.implementation",
    [
      {
        name: "system.token.transfer",
        value: "solana.org/system.token.transfer@1.0.0",
        detail: "",
      },
    ],
  ],
  [
    "registry.interface",
    [
      { name: "sends", value: `${TRANSFER},${PAYMENT}`, detail: "every action that pays out" },
      { name: "token.transfer", label: "Send … to …", value: TRANSFER, detail: "solana.org" },
      { name: "token.payment", label: "Pay …", value: PAYMENT, detail: "solana.org" },
    ],
  ],
  [
    "registry.payout.recipient",
    [
      {
        name: "sends",
        value: `${TRANSFER} to,${PAYMENT} to`,
        detail: "every action that pays out",
      },
    ],
  ],
]);

/// The interfaces of two organizations, and the majors of each, for the slots of a wait.
const INTERFACE_NAMES: readonly NamedValue[] = [
  ["solana.org", "labels.add", "Label … as …"],
  ["solana.org", "token.transfer", "Send … to …"],
  ["chewing.glass", "token.mint", "Mint …"],
].map(([organization = "", name = "", label = ""]) => ({
  name,
  label,
  value: name,
  detail: organization,
  requires: [{ kind: "registry.organization", value: organization }],
}));
const INTERFACE_MAJORS: readonly NamedValue[] = [
  ["solana.org", "token.transfer", "2"],
  ["solana.org", "token.transfer", "1"],
  ["solana.org", "labels.add", "1"],
].map(([organization = "", name = "", major = ""]) => ({
  name: major,
  value: major,
  detail: name,
  requires: [
    { kind: "registry.organization", value: organization },
    { kind: "registry.interface.name", value: name },
  ],
}));
NAMED.set("registry.interface.name", INTERFACE_NAMES);
NAMED.set("registry.interface.major", INTERFACE_MAJORS);

const base = testContext({ ownScope: SCOPE });
const context = testContext({ ownScope: SCOPE }, { kind: "wallet" }, new Map(), [], {
  ...base.offered,
  named: NAMED,
});
beforeEach(() => resetService(IMPLEMENTATION_DOCUMENTS));

const hint = (text: string) => hintAt(text, text.length, context);
const rows = (text: string) => hint(text).items.map((item) => item.label);
const read = (text: string) => parse(wordsOf(text), context);

describe("the own scope", () => {
  it("leaves the scope out of the phrase, and the words that name it", () => {
    expect(read("freeze this bunker").action?.id).toBe("solana.org/scope.story.freeze");
    expect(read("set lock to frozen").values).toEqual({ lock: "frozen" });
    expect(checked(read("give control to bob"), context).problems).toEqual({});
  });

  it("fills the wallet's own scope, and takes another that the command names", async () => {
    const inputs = async (text: string) => {
      const prepared = await prepare(read(text), context, testCommandService, VAULT);
      return prepared.kind === "ready" ? prepared.prepared.intent.inputs : prepared.message;
    };

    expect(await inputs("freeze this bunker")).toMatchObject({ scope: SCOPE });
    expect(await inputs(`freeze this bunker scope ${VAULT}`)).toMatchObject({ scope: VAULT });
  });
});

describe("closed sets", () => {
  it("reads 'only allow sends' as the actions it allows, and offers the labeled addresses story", () => {
    const shown = hint("only allow sends");
    expect(read("only allow sends").action?.id).toBe("solana.org/scope.story.onlyActions");
    expect(shown.header?.label).toBe("Complete");
    expect(shown.items.map((item) => item.label)).toEqual([
      "only allow sends to labeled addresses",
    ]);
    expect(shown.items[0]?.insert).toBe("sends to labeled addresses ");
    expect(rows("only allow sends ")[0]).toBe("only allow sends to labeled addresses");
  });

  it("reads 'only allow sends to labeled addresses' as one action, whose tail the box writes", () => {
    const parsed = read("only allow sends to labeled addresses");
    expect(parsed.action?.id).toBe("solana.org/scope.story.sendToLabeled");
    expect(parsed.roles.some((role) => role.kind === "extra")).toBe(false);
    expect(checked(parsed, context).problems).toEqual({});
    expect(read("only allow sends to").action?.id).toBe("solana.org/scope.story.sendToLabeled");
    expect(hint("only allow sends to labeled addresses").items).toEqual([]);
  });

  it("takes the group of the labeled addresses story as each send and its recipient", async () => {
    const text = "only allow sends to labeled addresses";
    const prepared = await prepare(read(text), context, testCommandService, VAULT);
    expect(prepared.kind === "ready" && prepared.prepared.intent.inputs.actions).toEqual([
      `${TRANSFER} to`,
      `${PAYMENT} to`,
    ]);
  });

  it("shows no ghost that repeats a tail word that the text holds", () => {
    const ghost = (text: string, caret = text.length) => {
      const shown = hintAt(text, caret, context);
      return `${shown.completion}${shown.rest}`;
    };
    const labeled = "only allow sends to labeled addresses";
    const each = "limit sends to 1 sol each";

    expect(ghost(labeled)).toBe("");
    expect(ghost(each)).toBe("");
    expect(hint(labeled).tab).toBe("addresses ");
    expect(ghost("only allow sends to labeled addr")).toBe("esses");
    expect(ghost("limit sends to 1 sol ea")).toBe("ch");
    expect(ghost(labeled, labeled.indexOf("addresses") + 4)).toBe("esses");
    expect(ghost(labeled, labeled.indexOf("labeled"))).not.toMatch(/labeled|addresses/);
    expect(ghost(each, each.indexOf("each"))).not.toMatch(/each/);
  });

  it("shows no ghost that repeats a tail word after a button writes the command", () => {
    const action = read("only allow sends to labeled addresses").action;
    const written =
      action === null ? null : valuesPlacement(action, { actions: "sends" }, "actions", context);
    const shown = written === null ? null : hintAt(written.text, written.caret, context);

    expect(written?.text.trim()).toBe("only allow sends to labeled addresses");
    expect(`${shown?.completion}${shown?.rest}`).not.toMatch(/labeled|addresses/);
  });

  it("finds the labeled addresses story by the word contacts", () => {
    expect(hint("contacts").items.map((item) => item.id)).toContain(
      "keyword-solana.org/scope.story.sendToLabeled"
    );
  });

  it("takes a group as each of its values", async () => {
    const prepared = await prepare(read("only allow sends"), context, testCommandService, VAULT);
    expect(prepared.kind === "ready" && prepared.prepared.intent.inputs.actions).toEqual([
      TRANSFER,
      PAYMENT,
    ]);
  });

  it("offers a publisher as the name starts, and no row for text that names none", () => {
    expect(rows("allow everything from ch")).toEqual(["chewing.glass"]);
    expect(rows("allow everything from allow sends")).toEqual([]);
    expect(hint("allow everything from xyz").tab).toBeNull();
    expect(checked(read("allow everything from xyz"), context).problems.organization).toBe(
      "xyz is not one of chewing.glass or solana.org"
    );
  });

  it("writes a keyword's command only when the rest names values of the action", () => {
    expect(rows("only allow sends").some((label) => label.includes("actions from"))).toBe(false);
    const named = rows("scope chewing.glass");
    expect(named).toEqual(
      expect.arrayContaining([
        "allow everything from chewing.glass",
        "only allow actions from chewing.glass",
      ])
    );
    expect(named).not.toContain("allow just chewing.glass");
    expect(named).not.toContain("block provider chewing.glass");
  });

  it("shows no keyword as a row's subtitle", () => {
    const details = [...hint("only").items, ...hint("lock").items, ...hint("scope").items].map(
      (item) => item.detail
    );
    expect(details).not.toContain("only");
    expect(details).not.toContain("lock");
    expect(details).not.toContain("scope");
  });

  it("lists an exact or a whole-phrase match before a partial one", () => {
    expect(rows("only allow")[0]).toBe("only allow");
    expect(rows("only allow token.")).toEqual(["Send … to …", "Pay …"]);
    expect(rows("only allow s")[0]).toBe("sends");
  });

  it("lists every action of the scope for the word scope", () => {
    const words = hint("scope").items.map((item) => item.word);
    expect(words).toEqual(expect.arrayContaining(["freeze this bunker", "set lock", "block"]));
  });
});

describe("the interface of a wait", () => {
  const wait = "wait 30 seconds before each";

  it("offers the interfaces of the organization that the command names, by their titles", () => {
    expect(rows(`${wait} solana.org action `)).toEqual(["Label … as …", "Send … to …"]);
    expect(rows(`${wait} chewing.glass action `)).toEqual(["Mint …"]);
    expect(hint(`${wait} solana.org action `).items[0]?.insert).toBe("labels.add major ");
  });

  it("offers the published majors of the named interface, the head's first", () => {
    expect(rows(`${wait} solana.org action token.transfer major `)).toEqual(["2", "1"]);
    expect(rows(`${wait} solana.org action labels.add major `)).toEqual(["1"]);
    expect(read(`${wait} solana.org action token.transfer major 2`).values).toMatchObject({
      organization: "solana.org",
      action: "token.transfer",
      major: "2",
    });
  });
});

describe("the header of a closed set", () => {
  it("asks for a value from the list, not for any text", () => {
    expect(hint("allow everything from ").header?.hint).toBe("one from the list");
    expect(hint("only allow ").header?.hint).toBe(
      "one from the list, or several separated by commas"
    );
  });
});

describe("the keywords of the scope and guard actions", () => {
  it("list both scope actions and guard actions for the word scope and for the word guard", () => {
    for (const word of ["scope", "guard"]) {
      const ids = hint(word).items.map((item) => item.id);
      expect(ids.some((id) => id.includes("/scope."))).toBe(true);
      expect(ids.some((id) => id.includes("/guard."))).toBe(true);
    }
  });
});
