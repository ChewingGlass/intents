// The generated walks of the tree's examples. They run offline over the saved world, with the
// service in process (`stub.ts`), so CI runs them on every change to a display.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { exampleRuns, keystrokesOf, misread } from "./examples";
import { TREE } from "./tree";
import type { FailureKind } from "./verdicts";
import { walk } from "./walk";
import { type WorldJson, worldOf } from "./world";

const WORLD = join(fileURLToPath(new URL(".", import.meta.url)), "fixtures", "world.json");
// The fixture is the JSON that `worldJson` wrote.
const world = worldOf(JSON.parse(readFileSync(WORLD, "utf8")) as WorldJson);

/// A known issue of a published document, which `intents/definitions/ux-baseline.json` holds too.
/// `failures` names the failures it explains, and `misread` that the command reads otherwise. An
/// issue that no longer shows fails the walk, so the entry goes when the document is fixed.
interface Known {
  issue: string;
  failures?: FailureKind[];
  misread?: true;
}

/// A quote row writes a quoted mint by its address (`fill/quote-reads.ts`, `quotedValue`), and names a
/// position that no list labels by its whole address (`fill/provenance.ts`, `venues`).
const RAW_QUOTE_ROWS: Known = {
  issue: "a quote row names a mint and a position by their whole addresses",
  failures: ["rawText"],
};

const KNOWN: Readonly<Record<string, Known>> = {
  "chewing.glass/liquidity.collect #0": RAW_QUOTE_ROWS,
  "chewing.glass/liquidity.remove #0": RAW_QUOTE_ROWS,
  "chewing.glass/vault.deposit #0": {
    issue: "min shares takes base units, because no read reports the share mint",
    failures: ["notPlanned"],
  },
  "ore.com/stake.claim #0": {
    issue: "miner.claim and stake.claim give one command",
    misread: true,
  },
  "ore.com/stake.deposit #0": {
    issue: "stake.deposit and chewing.glass/stake.delegate give one command",
    misread: true,
  },
};

describe("generated walks", () => {
  for (const run of exampleRuns(TREE, world)) {
    it(run.name, async () => {
      if (typeof run.command !== "string") throw new Error(run.command.problem);

      const walked = await walk({
        keys: keystrokesOf(run.command),
        command: run.command,
        context: run.context,
        service: run.service,
        feePayer: run.feePayer,
      });
      const known = KNOWN[run.name];
      const kinds = new Set(known?.failures ?? []);
      const failures = walked.failures.filter((failure) => !kinds.has(failure.kind));
      const misreads = misread(run, walked);
      const shown = [...kinds].every((kind) => walked.failures.some((one) => one.kind === kind));
      const stale =
        known !== undefined && (!shown || (known.misread === true) !== misreads.length > 0);

      expect({
        command: run.command,
        failures,
        misread: known?.misread === true ? [] : misreads,
        stale: stale ? known.issue : null,
      }).toEqual({ command: run.command, failures: [], misread: [], stale: null });
    });
  }
});
