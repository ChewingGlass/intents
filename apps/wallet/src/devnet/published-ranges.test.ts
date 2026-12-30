// The wallet names some definitions by a fixed range, such as the `guard.schedule` that starts a
// wait. The service refuses a range that no released version matches, so each range follows the
// `versions.lock.json` of its organization.

import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const root = (path: string) => new URL(`../../../../${path}`, import.meta.url);
const SOURCES = ["apps/wallet/src", "packages/intents-client/src"];
const RANGE = /"([a-z0-9.-]+\/[A-Za-z0-9.]+)@\^(\d+)[^"]*"/g;

const lockedVersions = (): Map<string, string> =>
  new Map(
    readdirSync(root("definitions"), { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .flatMap((entry) => {
        const lock = JSON.parse(
          readFileSync(root(`definitions/${entry.name}/versions.lock.json`), "utf8")
        ) as Record<string, { version: string }>;

        return Object.entries(lock).map(([id, { version }]): [string, string] => [id, version]);
      })
  );

/// Each range in a source file that is not a test, as `<id>@^<major>`.
const sourceRanges = (): string[] =>
  SOURCES.flatMap((source) =>
    readdirSync(root(source), { recursive: true, encoding: "utf8" })
      .filter((file) => /\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file))
      .flatMap((file) =>
        [...readFileSync(root(`${source}/${file}`), "utf8").matchAll(RANGE)].map(
          ([, id, major]) => `${id}@^${major}`
        )
      )
  );

describe("the fixed ranges of the wallet", () => {
  it("each match the released major version of their definition", () => {
    const locked = lockedVersions();
    const ranges = [...new Set(sourceRanges())];
    const released = (range: string) => {
      const [id = "", major = ""] = range.split("@^");

      return locked.get(id)?.split(".")[0] === major;
    };

    expect(ranges).toContain("solana.org/intents.guard.schedule@^3");
    expect(ranges.filter((range) => !released(range))).toEqual([]);
  });
});
