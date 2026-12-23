import { beforeEach, describe, expect, it } from "vitest";

import { prepare } from "#/fill/prepare";
import { slotPlacement } from "#/jump";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import { resetService, testCommandService } from "#/test/service";
import { BOB, VAULT, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const context = testContext();
const read = (text: string) => parse(wordsOf(text), context);
const TWO = `label ${BOB}, ${VOTE} as Bob, Vote`;

beforeEach(() => resetService(IMPLEMENTATION_DOCUMENTS));

describe("lists that go together", () => {
  it("gives each labelled address a kind, as the program requires", async () => {
    const parsed = read(TWO);
    expect(parsed.values.kinds).toBe("wallet,wallet");
    expect(checked(parsed, context)).toEqual({ problems: {}, missing: [] });

    const prepared = await prepare(parsed, context, testCommandService, VAULT);
    if (prepared.kind !== "ready") throw new Error("the command does not apply");
    expect(JSON.stringify(prepared)).toContain('"kinds":["wallet","wallet"]');
  });

  it("keeps the kinds that the person states, and the default of one address", () => {
    expect(read(`${TWO} kinds person, pool`).values.kinds).toBe("person,pool");
    expect(read(`label ${BOB} as Bob`).values.kinds).toBeUndefined();
  });

  it("does not write the filled kinds into the command, and still offers the option", () => {
    expect(slotPlacement(read(TWO), "labels", context)?.text).toBe(
      `label ${BOB}, ${VOTE} as Bob, Vote`
    );
    expect(hintAt(`${TWO} `, TWO.length + 1, context).items.map((row) => row.label)).toContain(
      "kinds"
    );
  });

  it("fills the kinds of a proposed label", () => {
    const multisig = testContext({}, { kind: "multisig", name: "treasury" });
    const parsed = parse(wordsOf(`propose transaction ${TWO}`), multisig);
    expect(parsed.nested?.parsed.values.kinds).toBe("wallet,wallet");
  });

  it("says when two lists differ in length", () => {
    expect(checked(read(`label ${BOB}, ${VOTE} as Bob`), context).problems).toEqual({
      labels: "1 given, and addresses holds 2. Give one for each",
    });
    expect(checked(read(`label ${BOB} as Bob kinds person, pool`), context).problems).toEqual({
      kinds: "2 given, and addresses holds 1. Give one for each",
    });
  });
});
