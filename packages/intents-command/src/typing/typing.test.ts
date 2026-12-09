// The typing walks of every offered action. CI replays the recorded fixtures. `pnpm typing --live`
// records them again from devnet. A walk passes when it shows no failure that its open issues do
// not list, and an open issue must still show, so a fix that lands makes its walk fail until the
// table drops the issue.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, describe, expect, it } from "vitest";

import { actionsIn } from "#/model/actions";
import { WALKS } from "./actions";
import { contextOf, LIVE, LIVE_SOURCE, loadWorld, tapeOf } from "./fixtures";
import type { FailureKind } from "./verdicts";
import { walk } from "./walk";
import type { World } from "./world";

const REPORT = process.env.TYPING_REPORT;
const TIMEOUT_MS = LIVE ? 300_000 : 20_000;

let world: World;

beforeAll(async () => {
  world = await loadWorld();
}, TIMEOUT_MS);

describe("typing walks", () => {
  it("walk every offered action", () => {
    for (const scope of ["wallet", "multisig"] as const) {
      const context = contextOf(world, { kind: "wallet" }, LIVE_SOURCE.organizations);
      const walked = new Set(WALKS.map((entry) => entry.interface));
      const missing = actionsIn(context.offered, scope).filter((action) => !walked.has(action.id));
      expect(missing.map((action) => action.id)).toEqual([]);
    }
  });

  for (const entry of WALKS) {
    it(
      entry.name,
      async () => {
        const tape = tapeOf(entry.name);
        const context = contextOf(world, entry.scope ?? { kind: "wallet" }, entry.organizations);
        const walked = await walk({
          keys: entry.keys,
          command: entry.command,
          ...(entry.values === undefined ? {} : { values: entry.values }),
          ...(entry.shows === undefined ? {} : { shows: entry.shows }),
          context,
          service: tape.service,
          feePayer: world.wallet.vault,
        });
        tape.save();
        if (REPORT !== undefined) {
          mkdirSync(REPORT, { recursive: true });
          writeFileSync(join(REPORT, `${entry.name}.json`), JSON.stringify(walked, null, 2));
        }

        const open = entry.open ?? [];
        const blocked: FailureKind[] = entry.blocked === undefined ? [] : ["notPlanned", "deadEnd"];
        const allowed = new Set([...open.flatMap((issue) => issue.kinds), ...blocked]);
        const unexplained = walked.failures.filter((failure) => !allowed.has(failure.kind));
        const shown = new Set(walked.failures.map((failure) => failure.kind));
        const stale = [
          ...open.filter((issue) => !issue.kinds.some((kind) => shown.has(kind))),
          ...(blocked.some((kind) => shown.has(kind)) || blocked.length === 0
            ? []
            : [entry.blocked]),
        ];

        expect(unexplained).toEqual([]);
        expect(stale).toEqual([]);
      },
      TIMEOUT_MS
    );
  }
});
