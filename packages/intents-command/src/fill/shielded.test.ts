import { describe, expect, it } from "vitest";
import { parse } from "#/parse";
import { testContext } from "#/test/definitions";
import { resetService, type TestImplementation, testCommandService } from "#/test/service";
import { VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { prepare } from "./prepare";

const transfer = (
  name: string,
  recipe: NonNullable<TestImplementation["recipe"]>
): TestImplementation => ({
  id: `chewing.glass/${name}.token.transfer`,
  version: "1.0.0",
  implements: "chewing.glass/token.transfer@^1",
  recipe,
});

const SHIELDED = transfer("privacyRings", "shielded");
const PUBLIC = transfer("splToken", "static");

async function chosenIn(text: string, implementations: TestImplementation[]) {
  resetService(implementations);
  const context = testContext();
  const preparation = await prepare(
    parse(wordsOf(text), context),
    context,
    testCommandService,
    VAULT
  );
  return preparation.kind === "problem" ? preparation : preparation.prepared.intent.implementation;
}

describe("a shielded implementation", () => {
  const send = `send 1 usdc to ${VAULT}`;

  it("leaves a plain send to the public one", async () => {
    expect(await chosenIn(send, [SHIELDED, PUBLIC])).toContain(PUBLIC.id);
  });

  it("runs when via names it", async () => {
    expect(await chosenIn(`${send} via ${SHIELDED.id}`, [SHIELDED, PUBLIC])).toContain(SHIELDED.id);
  });

  it("does not hide that two public ones apply", async () => {
    const two = [SHIELDED, PUBLIC, transfer("token2022", "program")];

    expect(await chosenIn(send, two)).toMatchObject({
      message: "More than one route can run this. Pick one with via.",
    });
  });
});
