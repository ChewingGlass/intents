import { describe, expect, it } from "vitest";

import { CATALOG, TRANSFER, TRANSFER_ALL } from "@/test/catalog";
import { reachSentence } from "./reach-sentence";
import type { Reach, ReachRow } from "./send-limits";

const row = (id: string, reach: Reach): ReachRow => {
  const action = CATALOG.actions.find((one) => one.id === id);
  if (action === undefined) throw new Error(`no action ${id}`);

  return { action, reach };
};

describe("the sentence of who a bunker can pay", () => {
  it("is anyone when no entry limits the recipients", () => {
    expect(reachSentence([row(TRANSFER, "anyone"), row(TRANSFER_ALL, "anyone")], 2)).toBe(
      "Anyone."
    );
  });

  it("names the actions that pay only some addresses by the words before their values", () => {
    expect(reachSentence([row(TRANSFER, "labeled"), row(TRANSFER_ALL, "anyone")], 2)).toBe(
      "Anyone. With Send, it pays only your labeled addresses."
    );
    expect(reachSentence([row(TRANSFER, "labeled"), row(TRANSFER_ALL, "limited")], 2)).toBe(
      "Only some addresses. With Send, it pays only your labeled addresses. With Send all, it pays only the addresses that its limits allow."
    );
  });

  it("counts the labeled addresses when only they can receive", () => {
    expect(reachSentence([row(TRANSFER, "labeled"), row(TRANSFER_ALL, "none")], 1)).toBe(
      "Only your labeled addresses (1)."
    );
    expect(reachSentence([row(TRANSFER, "labeled")], 0)).toBe(
      "Only your labeled addresses (0). You have none yet, so this bunker cannot send."
    );
    expect(reachSentence([row(TRANSFER, "none")], 0)).toBe("Nobody. This bunker cannot send.");
  });
});
