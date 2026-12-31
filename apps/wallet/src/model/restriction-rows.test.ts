import { describe, expect, it } from "vitest";

import { CATALOG, TRANSFER, TRANSFER_ALL } from "@/test/catalog";
import { restrictionRows } from "./restriction-rows";

const IN_LABEL_BOOK = [{ name: "to", operator: 5, value: "wallet" }];

describe("the rows of a scope's restrictions", () => {
  it("joins the labeled addresses limit of every send into one row, and removes each of them", () => {
    const rows = restrictionRows(
      [
        { rule: `interface:${TRANSFER}@^1`, limits: IN_LABEL_BOOK },
        { rule: `interface:${TRANSFER_ALL}@^1`, limits: IN_LABEL_BOOK },
      ],
      CATALOG
    );

    expect(rows).toEqual([
      {
        title: "Sends go only to labeled addresses",
        detail: "For Send and Send all.",
        remove: [
          `limit:interface:${TRANSFER}@^1 where to in label book as wallet`,
          `limit:interface:${TRANSFER_ALL}@^1 where to in label book as wallet`,
        ],
      },
    ]);
  });

  it("names each deny, and an amount limit by its words", () => {
    const rows = restrictionRows(
      [
        { rule: `interface:${TRANSFER_ALL}@^1`, limits: [] },
        { rule: `interface:${TRANSFER}@^1`, limits: [{ name: "amount", operator: 2, value: "5" }] },
      ],
      CATALOG
    );

    expect(rows.map(({ title }) => title)).toEqual([
      "Blocked: Send all … to …, from any provider",
      "Amount at most 5.",
    ]);
    expect(rows[0]?.remove).toEqual([`deny:interface:${TRANSFER_ALL}@^1`]);
  });

  it("removes a restriction by its stored hash when a limit has no text that the page can write", () => {
    const memo = [{ name: "memo", operator: 0, value: null }];
    const [unread] = restrictionRows([{ rule: `interface:${TRANSFER}@^1`, limits: memo }], CATALOG);
    expect(unread?.remove).toBeNull();

    const [hashed] = restrictionRows(
      [{ rule: `interface:${TRANSFER}@^1`, limits: memo, hash: "Hash1" }],
      CATALOG
    );
    expect(hashed?.remove).toEqual([`limit:interface:${TRANSFER}@^1 entry Hash1`]);
  });
});
