import { describe, expect, it } from "vitest";

import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, VAULT, VOTE } from "#/test/wallet";
import { acceptedRow } from "./accept";
import { acceptedPlacement, slotPlacement } from "./jump";
import { type Placement, parse } from "./parse";
import { wordsOf } from "./words";

const context = testContext();
const placed = (text: string, key: string) => {
  const placement = slotPlacement(parse(wordsOf(text), context), key, context);
  return { text: placement?.text ?? "", caret: placement?.caret ?? -1 };
};

/// A click on a slot's chip, as the bar makes it.
const jump = (from: Placement, key: string): Placement =>
  slotPlacement(parse(wordsOf(from.text), context), key, context) ?? from;

/// A click on the row `label` of the list at the caret, as the bar makes it.
const click = (from: Placement, label: string): Placement => {
  const hint = hintAt(from.text, from.caret, context, from.slot ?? null);
  const item = hint.items.find((row) => row.label === label);
  if (item === undefined)
    throw new Error(`no row ${label} in ${hint.items.map((row) => row.label)}`);

  const text = from.text.slice(0, hint.start) + item.insert + from.text.slice(hint.end).trimStart();
  const filled = hint.active?.kind === "slot" ? hint.active.key : null;
  return acceptedPlacement(text, filled, item.insert !== "", context) ?? from;
};
const slotAtCaret = (text: string, key: string) => {
  const placement = placed(text, key);
  return hintAt(placement.text, placement.caret, context, key).active;
};

describe("slotPlacement", () => {
  it("puts the caret in an empty word where an empty earlier slot goes", () => {
    const placement = placed("swap sol for usdc", "amount");
    expect(placement).toEqual({ text: "swap  sol for usdc", caret: 5 });
    expect(slotAtCaret("swap sol for usdc", "amount")).toEqual({ kind: "slot", key: "amount" });
  });

  it("fills the chosen slot even when an earlier slot is empty", () => {
    const placement = placed("swap ", "sell");
    const hint = hintAt(placement.text, placement.caret, context, "sell");
    expect(hint.active).toEqual({ kind: "slot", key: "sell" });
    expect(hint.items[0]?.insert).toBe("SOL for ");
  });

  it("puts the caret after the filler words of an empty later slot", () => {
    expect(placed("swap ", "buy")).toEqual({ text: "swap for ", caret: 9 });
    expect(placed("swap 1 sol", "buy")).toEqual({ text: "swap 1 sol for ", caret: 15 });
  });

  it("puts the caret before the value of a filled slot, so the list offers every value", () => {
    const placement = placed("send 1 sol to bob", "mint");
    expect(placement).toEqual({ text: "send 1 sol to bob", caret: 7 });
    const hint = hintAt(placement.text, placement.caret, context);
    expect(hint.active).toEqual({ kind: "slot", key: "mint" });
    expect(hint.items.map((item) => item.label)).toEqual(["SOL", "USDC", "GLAS"]);
  });

  it("keeps the options that the command sets", () => {
    expect(placed('send 1 sol to bob memo "hi there"', "to").text).toBe(
      'send 1 sol to bob memo "hi there"'
    );
    expect(placed("send 1 sol to bob memo none", "memo")).toEqual({
      text: "send 1 sol to bob memo none",
      caret: 23,
    });
  });
});

describe("acceptedPlacement", () => {
  const swap = { text: "swap ", caret: 5 };

  it("writes the command in the template's order after a jump to a later slot and back", () => {
    const sold = click(jump(swap, "sell"), "SOL");
    expect(sold).toEqual({ text: "swap sol for ", caret: 13, slot: "buy" });

    const bought = click(sold, "USDC");
    expect(bought).toEqual({ text: "swap  sol for usdc", caret: 5, slot: "amount" });
    expect(click(bought, "half")).toEqual({ text: "swap 0.75 sol for usdc ", caret: 23 });
  });

  it("gives Tab the same pool name that a click writes", () => {
    const text = "swap 0.75 sol for usdc pool ";
    const hint = hintAt(text, text.length, context, null);
    expect(hint.items.find((row) => row.label === "Orca SOL/devUSDC")?.insert).toBe(
      "orca sol/devusdc "
    );
  });

  it("writes a pool chosen by a click as its whole name, as a person types it", () => {
    const bought = click(click(click(jump(swap, "sell"), "SOL"), "USDC"), "half");
    const pool = click(bought, "pool");
    expect(pool).toEqual({ text: "swap 0.75 sol for usdc pool ", caret: 28 });
    expect(click(pool, "Orca SOL/devUSDC").text).toBe(
      "swap 0.75 sol for usdc pool orca sol/devusdc "
    );
    expect(click(click(pool, "Orca SOL/devUSDC"), "none").text).toBe(
      "swap 0.75 sol for usdc pool orca sol/devusdc"
    );
  });

  it("writes a list's values separated by commas, each in the words a person types", () => {
    const listed = `create multisig of bob,${VOTE} needing 2`;
    expect(placed(listed, "members").text).toBe(`create multisig of bob, ${VOTE} needing 2`);

    const typed = `label ${VOTE}, `;
    const added = click({ text: typed, caret: typed.length }, "bob");
    const text = `label ${VOTE}, bob as `;
    expect(added).toEqual({ text, caret: text.length, slot: "labels" });
  });

  it("writes the whole name of a value, as a person types it", () => {
    const text = 'deposit 1 sol into "Kamino Lend SOL" ';
    expect(acceptedPlacement(text, "vault", true, context)?.text).toBe(
      "deposit 1 sol into kamino lend sol "
    );
  });

  it("writes the vault by the label that the owner's book gives it, and keeps it on a jump", () => {
    const book = [
      { name: "my vault", address: VAULT, kind: "wallet" },
      { name: "bob", address: BOB, kind: "person" },
    ];
    const labeled = testContext({ book });
    const typed = "create multisig of ";
    const hint = hintAt(typed, typed.length, labeled, null);
    const row = hint.items.find((item) => item.label === "my vault");
    expect(row?.insert).toBe("my vault needing ");

    const picked = acceptedRow(typed, hint, row?.insert ?? "", labeled);
    expect(picked.placement.text).toBe("create multisig of my vault needing ");

    const text = "create multisig of my vault, bob needing 1";
    const jumped = slotPlacement(parse(wordsOf(text), labeled), "threshold", labeled);
    expect(jumped?.text).toBe(text);
  });

  it("does not offer the vault when the owner's book does not label it", () => {
    const typed = "create multisig of ";
    const hint = hintAt(typed, typed.length, context, null);
    expect(hint.items.map((item) => item.label)).toEqual(["bob"]);
  });
});
