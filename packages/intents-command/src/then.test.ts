import { describe, expect, it } from "vitest";

import { acceptedRow } from "#/accept";
import type { Scope } from "#/context";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB } from "#/test/wallet";
import { firstStep, type StepSplit } from "#/then";
import { wordsOf } from "#/words";

const WALLET: Scope = { kind: "wallet" };
const split = (text: string, scope: Scope = WALLET) => firstStep(text, testContext({}, scope));

/// Each step's command, as the wallet takes them one at a time.
function steps(text: string): string[] {
  const { command, next }: StepSplit = split(text);
  return next === null ? [command.trim()] : [command.trim(), ...steps(next.text)];
}

describe("then", () => {
  it("splits a command after each whole command", () => {
    expect(steps("send 1 sol to bob then send 2 sol to bob")).toEqual([
      "send 1 sol to bob",
      "send 2 sol to bob",
    ]);
    expect(steps("send 1 sol to bob THEN send 2 sol to bob then stake 1 sol with vgc")).toEqual([
      "send 1 sol to bob",
      "send 2 sol to bob",
      "stake 1 sol with vgc",
    ]);
  });

  it("states where the next step starts", () => {
    const text = "send 1 sol to bob then send 2 sol to bob";
    expect(split(text)).toEqual({
      command: "send 1 sol to bob ",
      next: { start: text.indexOf(" send 2"), text: " send 2 sol to bob" },
    });
  });

  it("starts an empty next step after a trailing then", () => {
    expect(split("send 1 sol to bob then")).toEqual({
      command: "send 1 sol to bob ",
      next: { start: 22, text: "" },
    });
  });

  it("reads then as a value while the command still misses one", () => {
    expect(steps("send 1 sol to then")).toEqual(["send 1 sol to then"]);
    expect(steps(`label ${BOB} as then`)).toEqual([`label ${BOB} as then`]);
    expect(steps("send memo then 1 sol to bob")).toEqual(["send memo then 1 sol to bob"]);
    expect(steps("send 1 sol to then then send 2 sol to bob")).toEqual([
      "send 1 sol to then",
      "send 2 sol to bob",
    ]);
  });

  it("ends a memo at then, and keeps a quoted then in it", () => {
    expect(steps("send 1 sol to bob memo pay then send 2 sol to bob")).toEqual([
      "send 1 sol to bob memo pay",
      "send 2 sol to bob",
    ]);
    expect(steps('send 1 sol to bob memo "pay then go"')).toEqual([
      'send 1 sol to bob memo "pay then go"',
    ]);
    expect(steps('send 1 sol to bob "then" send')).toEqual(['send 1 sol to bob "then" send']);
  });

  it("splits a step whose value is wrong, so that step shows its own problem", () => {
    expect(steps("send 1 sol to nobody then send 2 sol to bob")).toEqual([
      "send 1 sol to nobody",
      "send 2 sol to bob",
    ]);
  });

  it("reads the second then of then then as the next step's command", () => {
    expect(steps("send 1 sol to bob then then send 2 sol to bob")).toEqual([
      "send 1 sol to bob",
      "then send 2 sol to bob",
    ]);
    expect(parse(wordsOf("then send 2 sol to bob"), testContext()).action).toBeNull();
  });

  it("is an ordinary word on a multisig's page", () => {
    const text = "send 1 sol to bob then send 2 sol to bob";
    expect(split(text, { kind: "multisig", name: "team" }).next).toBeNull();
  });

  it("counts a then that is still being typed as missing, not as a problem", () => {
    const context = testContext();
    const result = checked(parse(wordsOf("send 1 sol to bob th"), context), context);
    expect(result.problems).toEqual({});
    expect(result.missing).toEqual(["@extra"]);
  });
});

describe("then in the list", () => {
  const context = testContext();
  const at = (text: string) => hintAt(text, text.length, context);

  it("offers then once the command is whole, and Tab writes it", () => {
    expect(at("send 1 sol to bob ").items.map((item) => item.label)).toContain("then");
    expect(at("send 1 sol to bob th").tab).toBe("then ");
    expect(at("send 1 sol to bob th").completion).toBe("en");
    expect(at("send 1 sol to ").items.map((item) => item.label)).not.toContain("then");
  });

  it("offers no then on a multisig's page", () => {
    const multisig = testContext({}, { kind: "multisig", name: "team" });
    const text = "send 1 sol to bob ";
    expect(hintAt(text, text.length, multisig).items.map((item) => item.label)).not.toContain(
      "then"
    );
  });

  it("reads the step after then for a caret there", () => {
    const text = "send 1 sol to bob then send 2 sol to ";
    const hint = at(text);
    expect(hint.items.map((item) => item.label)).toEqual(["bob"]);
    expect(hint.start).toBe(text.length);
    expect(at("send 1 sol to bob then se").items.map((item) => item.word)).toContain("send");
  });

  it("reads the first step for a caret before then", () => {
    const text = "send 1 sol to bob then send 2 sol to bob";
    const caret = "send 1 ".length;
    expect(hintAt(text, caret, context).active).toEqual({ kind: "slot", key: "mint" });
  });

  it("keeps the other steps when a row is accepted", () => {
    const text = "send 1 sol to bob then send 2 sol to ";
    const hint = at(text);
    const accepted = acceptedRow(text, hint, hint.items[0]?.insert ?? "", context);
    expect(accepted.placement.text).toBe(`${text}bob `);
    const thenRow = at("send 1 sol to bob ");
    const then = acceptedRow("send 1 sol to bob ", thenRow, "then ", context);
    expect(then.placement.text).toBe("send 1 sol to bob then ");
  });
});
