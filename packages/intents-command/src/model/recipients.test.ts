import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { NOT_RECIPIENT_KINDS } from "./recipients";

const SPEC = new URL("../../../../crates/core/spec/src/registry/labels.rs", import.meta.url);

/// The kinds of `NOT_RECIPIENT_KINDS` in the spec crate, which the registry's `in label book` limit reads.
function specKinds(): string[] {
  const declaration = /pub const NOT_RECIPIENT_KINDS: \[&str; \d+\] = \[([^\]]*)\];/.exec(
    readFileSync(SPEC, "utf8")
  );
  if (declaration === null) throw new Error("the spec declares no NOT_RECIPIENT_KINDS");

  return [...(declaration[1] ?? "").matchAll(/"([^"]*)"/g)].map((kind) => kind[1] ?? "");
}

describe("the kinds that name no recipient", () => {
  it("are the kinds that the registry refuses under an in label book limit", () => {
    expect([...NOT_RECIPIENT_KINDS].sort()).toEqual(specKinds().sort());
  });
});
