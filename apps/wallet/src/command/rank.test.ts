import { describe, expect, it } from "vitest";

import { hintAt } from "@/command/suggest";
import { actionsIn } from "@/model/actions";
import { testContext } from "@/test/definitions";
import { topActing } from "./context";
import { rankedActions } from "./rank";

const rankedIds = (recent: readonly string[] = []) => {
  const context = testContext({}, { kind: "wallet" }, new Map(), recent);
  return rankedActions(actionsIn(context.offered, "wallet"), context, topActing(context)).map(
    (action) => action.id
  );
};

describe("rankedActions", () => {
  it("ranks the registry's actions below send and swap for a wallet that holds tokens", () => {
    const ids = rankedIds();
    const registry = ids.filter((id) => id.startsWith("chewing.glass/registry."));
    const lastEveryday = Math.max(
      ids.indexOf("chewing.glass/token.transfer"),
      ids.indexOf("chewing.glass/token.swap")
    );
    expect(registry.length).toBeGreaterThan(0);
    expect(registry.every((id) => ids.indexOf(id) > lastEveryday)).toBe(true);
  });

  it("moves a recently used action to the top, before the empty bar's other actions", () => {
    const recent = ["chewing.glass/registry.setHead", "chewing.glass/token.burn"];
    expect(rankedIds(recent).slice(0, 2)).toEqual(recent);

    const context = testContext({}, { kind: "wallet" }, new Map(), recent);
    expect(hintAt("", 0, context).items[0]?.id).toBe("verb-chewing.glass/registry.setHead");
  });
});
