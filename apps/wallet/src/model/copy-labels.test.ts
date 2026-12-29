import { describe, expect, it } from "vitest";

import { missingContacts, nextCopyBatch } from "@/model/copy-contacts";

const entry = (name: string, at: number, kind = "wallet") => ({
  name,
  address: `${String(at).padStart(4, "0")}${"1".repeat(40)}`,
  kind,
});

describe("missingContacts", () => {
  it("keeps only the entries whose address and name the target lacks", () => {
    const target = [entry("bob", 1)];
    const source = [entry("bob", 1), entry("Bob", 2), entry("alice", 3), entry("carol", 4)];

    expect(missingContacts(source, target).copyable.map((row) => row.name)).toEqual([
      "alice",
      "carol",
    ]);
  });

  it("sets apart a name with a comma, which the command cannot write", () => {
    const missing = missingContacts([entry("Smith, Jo", 1), entry("ann", 2)], []);

    expect(missing.copyable.map((row) => row.name)).toEqual(["ann"]);
    expect(missing.refused.map((row) => row.name)).toEqual(["Smith, Jo"]);
  });
});

describe("nextCopyBatch", () => {
  it("copies a small book in one command, with each kind", () => {
    const batch = nextCopyBatch([entry("ann", 1), entry("Ops", 2, "multisig")]);

    expect(batch.later).toBe(0);
    expect(batch.now.map((row) => row.bookKind)).toEqual(["wallet", "multisig"]);
  });

  it("splits a large book at the message limit, in order, and drops none", () => {
    const book = Array.from({ length: 30 }, (_, at) => entry(`friend number ${at}`, at));
    const first = nextCopyBatch(book);

    expect(first.now.length).toBeGreaterThan(0);
    expect(first.now.length).toBeLessThan(30);
    expect(first.now.length + first.later).toBe(30);
    expect(first.now.map((row) => row.name)).toEqual(
      book.slice(0, first.now.length).map((row) => row.name)
    );

    const second = nextCopyBatch(book.slice(first.now.length));
    expect(second.now[0]?.name).toBe(book[first.now.length]?.name);
  });

  it("keeps each command's entries within the message's room", () => {
    const book = Array.from({ length: 40 }, (_, at) =>
      entry("n".repeat(30), at, "liquidity.position")
    );
    const { now } = nextCopyBatch(book);
    const used = now.reduce((total, row) => total + row.address.length + 30 + 18 + 6, 0);

    expect(used).toBeLessThanOrEqual(1_024 - 448);
  });
});
