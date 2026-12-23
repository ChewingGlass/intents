import { describe, expect, it } from "vitest";
import { actionsIn } from "#/model/actions";
import type { Proposal } from "#/model/wallet";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, VOTE } from "#/test/wallet";
import { topActing } from "./context";
import { rankedActions } from "./rank";

const rankedIds = (recent: readonly string[] = []) => {
  const context = testContext({}, { kind: "wallet" }, new Map(), recent);
  return rankedActions(actionsIn(context.offered, "wallet"), context, topActing(context)).map(
    (action) => action.id
  );
};

describe("the list of a multisig's page", () => {
  const { wallet } = testContext();
  const labels = (text: string, proposals: Proposal[]) => {
    const multisig = {
      name: "ops",
      address: VOTE,
      vault: BOB,
      threshold: 2,
      holdings: wallet.holdings,
      proposals,
    };
    const context = testContext({ multisigs: [multisig] }, { kind: "multisig", name: "ops" });
    return hintAt(text, text.length, context).items.map((item) => item.label);
  };

  it("starts with a proposal, and with the votes that wait", () => {
    const waiting: Proposal = {
      index: "3",
      description: "send 1 SOL",
      approvals: [],
      offer: { form: "transaction", verbs: ["approve"], description: "send 1 SOL" },
    };
    expect(labels("", [])[0]).toBe("propose transaction");
    expect(labels("", [waiting]).slice(0, 2)).toEqual([
      "approve transaction",
      "propose transaction",
    ]);
  });

  it("starts the proposed transactions with send, then the other uses of held tokens", () => {
    const inner = labels("propose transaction ", []);
    expect(inner[0]).toBe("send");
    expect(inner.indexOf("swap")).toBeLessThan(inner.indexOf("withdraw"));
    expect(inner.indexOf("swap")).toBeLessThan(inner.indexOf("label"));
  });
});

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
