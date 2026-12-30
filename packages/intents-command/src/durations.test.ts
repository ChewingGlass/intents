// A duration that a person types in any time unit, for an input whose label kind names its unit.

import { beforeEach, describe, expect, it } from "vitest";

import { prepare } from "#/fill/prepare";
import { durationIn, durationText } from "#/model/durations";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import { resetService, testCommandService } from "#/test/service";
import { VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";

const context = testContext({ ownScope: "Stake11111111111111111111111111111111111111" });
const read = (text: string) => parse(wordsOf(text), context);

async function inputs(text: string) {
  const prepared = await prepare(read(text), context, testCommandService, VAULT);
  return prepared.kind === "ready" ? prepared.prepared.intent.inputs : prepared.message;
}

beforeEach(() => resetService(IMPLEMENTATION_DOCUMENTS));

describe("a duration", () => {
  it("reads any unit and writes the whole number in the input's unit", () => {
    expect(durationIn("5 minutes", "seconds")).toBe(300n);
    expect(durationIn("90s", "seconds")).toBe(90n);
    expect(durationIn("2 days", "hours")).toBe(48n);
    expect(durationIn("24", "hours")).toBe(24n);
    expect(durationIn("90 minutes", "hours")).toBeNull();
    expect(durationIn("soon", "seconds")).toBeNull();
  });

  it("shows a value in the largest unit that holds it whole", () => {
    expect(durationText(259_200n, "seconds")).toBe("3 days");
    expect(durationText(5_400n, "seconds")).toBe("90 minutes");
    expect(durationText(1n, "hours")).toBe("1 hour");
  });

  it("goes into the intent in the input's own unit", async () => {
    expect(await inputs("expire signed messages after 5 minutes")).toMatchObject({ seconds: 300 });
    expect(await inputs("wait before allowing more for 2 days")).toMatchObject({ hours: 48 });
  });

  it("refuses a time that is no whole number of the input's unit", () => {
    expect(checked(read("wait before allowing more for 90 minutes"), context).problems.hours).toBe(
      "a time in whole hours, such as 3 days, 2 hours or 90 seconds"
    );
  });

  it("fills a builder's wait in slots from the version's wait, at the measured slot time", async () => {
    expect(await inputs("use new versions only after 3 days")).toMatchObject({
      seconds: "259200",
      builderSlots: "648000",
    });
  });
});
