// A person erases a value that a Tab wrote, then types it again. The text stays as the person left
// it at every key, and no step shows `NaN` or `undefined`.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { exampleRuns } from "./examples";
import { TREE } from "./tree";
import { type Keystroke, walk } from "./walk";
import { type WorldJson, worldOf } from "./world";

const WORLD = join(fileURLToPath(new URL(".", import.meta.url)), "fixtures", "world.json");
const world = worldOf(JSON.parse(readFileSync(WORLD, "utf8")) as WorldJson);

interface Case {
  interfaceId: string;
  prefix: string;
  /// The text that the Tab writes after the prefix, and the value in it.
  filled: string;
  value: string;
}

const CASES: Case[] = [
  {
    interfaceId: "chewing.glass/token.create",
    prefix: "create token Glass GLS https://example.com/glass.json 1000 ",
    filled: "mint rent ",
    value: "0.0015",
  },
];

describe("erasing a value that Tab wrote", () => {
  for (const { interfaceId, prefix, filled, value } of CASES) {
    it(`${interfaceId} keeps each erased state and takes a new value`, async () => {
      const run = exampleRuns(TREE, world).find((one) => one.interfaceId === interfaceId);
      if (run === undefined) throw new Error(`no example for ${interfaceId}`);

      const written = `${prefix}${filled}${value} `;
      const keys: Keystroke[] = [
        { type: prefix },
        { tab: true },
        { erase: value.length + 1 },
        { type: "7" },
        { erase: 1 },
        { type: "0.00" },
      ];
      const walked = await walk({
        keys,
        command: "unchecked",
        context: run.context,
        service: run.service,
        feePayer: run.feePayer,
      });

      const erased = walked.steps
        .filter((step) => step.key === "backspace")
        .map((step) => step.text);
      expect(erased.slice(0, value.length + 1)).toEqual(
        Array.from({ length: value.length + 1 }, (_, count) =>
          written.slice(0, written.length - 1 - count)
        )
      );
      expect(walked.steps.map((step) => step.text).join("\n")).not.toMatch(/NaN|undefined/);
      for (const step of walked.steps)
        expect(JSON.stringify(step)).not.toMatch(/NaN|undefined|Cannot read/);

      expect(walked.failures.filter((failure) => failure.kind === "crashed")).toEqual([]);
      expect(walked.text).toBe(`${prefix}${filled.trimEnd()} 0.00`);
    });
  }
});
