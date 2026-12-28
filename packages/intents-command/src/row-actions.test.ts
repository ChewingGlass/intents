import { describe, expect, it } from "vitest";

import { actionsIn } from "#/model/actions";
import { type Step, slotStep } from "#/model/grammar";
import type { SlotType } from "#/model/slot-type";
import type { Multisig } from "#/model/wallet";
import { testContext } from "#/test/definitions";
import { BOB, USDC_MINT, VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { parse } from "./parse";
import { namingAction, rowActions, valuesRowActions } from "./row-actions";

const context = testContext();
const usdc = { kind: "token" as const, address: USDC_MINT, name: "USDC" };
const ids = (row: Parameters<typeof rowActions>[0]) =>
  rowActions(row, context).map((offered) => offered.action.id);

describe("rowActions", () => {
  it("offers a token every action with a mint slot, and no action without one", () => {
    const takesToken = (labelKind: string | null) => labelKind === null || labelKind === "mint";
    const mintActions = actionsIn(context.offered, "wallet")
      .filter((action) =>
        action.phrase.steps.some(
          (step) =>
            step.kind === "slot" && step.type.kind === "mint" && takesToken(step.type.labelKind)
        )
      )
      .map((action) => action.id);
    expect(ids(usdc)).toEqual(expect.arrayContaining(mintActions));
    expect(ids(usdc)).toEqual(
      expect.arrayContaining([
        "chewing.glass/token.transfer",
        "chewing.glass/token.swap",
        "chewing.glass/token.burn",
        "chewing.glass/labels.add",
      ])
    );
    expect(ids(usdc)).not.toContain("chewing.glass/stake.delegate");
    expect(ids(usdc)).not.toContain("chewing.glass/registry.approve");
  });

  it("offers a held position the actions of its kind, which a token does not get", () => {
    const position = {
      kind: "position" as const,
      address: "PosiTion1111111111111111111111111111111111",
      name: null,
      labelKind: "liquidity.position",
    };
    expect(ids(position)).toEqual(
      expect.arrayContaining([
        "chewing.glass/liquidity.add",
        "chewing.glass/liquidity.remove",
        "chewing.glass/liquidity.collect",
        "chewing.glass/liquidity.close",
      ])
    );
    expect(ids(position)).not.toContain("chewing.glass/token.transfer");
    expect(ids(usdc)).not.toContain("chewing.glass/liquidity.close");

    const retire = rowActions(position, context).find(
      (offered) => offered.action.id === "chewing.glass/liquidity.close"
    );
    expect(retire?.placement.text).toContain(position.address);
  });

  it("offers a collectible only the actions that take any addresses", () => {
    const collectible = { kind: "collectible" as const, address: USDC_MINT, name: "Glass One" };
    expect(ids(collectible)).toContain("chewing.glass/labels.add");
    expect(ids(collectible)).not.toContain("chewing.glass/token.transfer");
  });

  it("writes the token in its slot and puts the caret at the next empty slot", () => {
    const send = rowActions(usdc, context).find(
      (offered) => offered.action.id === "chewing.glass/token.transfer"
    );
    expect(send?.placement).toEqual({ text: "send usdc to ", caret: 13, slot: "to" });
  });

  it("fills a label with the row's name, and leaves it empty for a row without one", () => {
    const label = (name: string | null) =>
      rowActions({ ...usdc, name }, context).find(
        (offered) => offered.action.id === "chewing.glass/labels.add"
      );
    expect(label("USDC")?.names).toBe(true);
    expect(label("USDC")?.placement).toEqual({
      text: `label ${USDC_MINT} as USDC`,
      caret: `label ${USDC_MINT} as USDC`.length,
    });
    expect(label(null)?.placement.text).toBe(`label ${USDC_MINT} as `);
  });

  it("offers a plain address, such as the vault, the label that names it", () => {
    const vault = { kind: "address" as const, address: VAULT, name: "my vault" };
    const label = rowActions(vault, context).find((offered) => offered.names);
    expect(label?.action.id).toBe("chewing.glass/labels.add");
    expect(label?.placement.text).toBe(`label ${VAULT} as "my vault"`);
    expect(ids(vault)).not.toContain("chewing.glass/token.transfer");
  });

  it("writes the kind that the row's label keeps, so a multisig stays one in the book", () => {
    const multisig = { kind: "address" as const, address: BOB, name: "Ops", bookKind: "multisig" };
    const label = rowActions(multisig, context).find((offered) => offered.names);
    expect(label?.placement.text).toBe("label bob as Ops kinds multisig");
    expect(parse(wordsOf(label?.placement.text ?? ""), context).values).toEqual({
      addresses: "bob",
      labels: "Ops",
      kinds: "multisig",
    });
  });
});

describe("namingAction", () => {
  it("names several addresses in one command, each with its kind", () => {
    const rows = [
      { address: USDC_MINT, name: "USDC", bookKind: "mint" },
      { address: VAULT, name: "Kamino Lend USDC", bookKind: "vault" },
    ];
    const naming = namingAction(rows, context);

    expect(naming?.action.id).toBe("chewing.glass/labels.add");
    expect(parse(wordsOf(naming?.placement.text ?? ""), context).values).toEqual({
      addresses: `${USDC_MINT},${VAULT}`,
      labels: "USDC,Kamino Lend USDC",
      kinds: "mint,vault",
    });
  });

  it("offers no command without a row, or on a page that offers no naming action", () => {
    const multisigPage = testContext({}, { kind: "multisig", name: "team" });
    const row = { address: USDC_MINT, name: "USDC", bookKind: "mint" };

    expect(namingAction([], context)).toBeNull();
    expect(namingAction([row], multisigPage)).toBeNull();
  });
});

const TEAM: Multisig = {
  name: "team",
  // biome-ignore lint/security/noSecrets: a public devnet address.
  address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
  vault: BOB,
  threshold: 2,
  holdings: [],
  proposals: [{ index: "3", description: "token transfer", approvals: [] }],
};
const proposal = { values: { multisig: TEAM.address, proposal: "3" } };

describe("valuesRowActions", () => {
  const onPage = testContext({ multisigs: [TEAM] }, { kind: "multisig", name: TEAM.name });
  const placements = (context: typeof onPage) =>
    Object.fromEntries(
      valuesRowActions(proposal, context).map((offered) => [
        offered.action.id,
        offered.placement.text,
      ])
    );

  it("offers a proposal every vote, written in full on the multisig's page", () => {
    expect(placements(onPage)).toEqual({
      "chewing.glass/multisig.approve": "approve transaction #3",
      "chewing.glass/multisig.approveConfig": "approve change #3",
      "chewing.glass/multisig.reject": "reject transaction #3",
      "chewing.glass/multisig.cancel": "cancel transaction #3",
      "chewing.glass/multisig.execute": "execute transaction #3",
      "chewing.glass/multisig.executeConfig": "execute change #3",
    });
  });

  it("fills every slot of a template that takes several of the row's kinds", () => {
    const [approve] = actionsIn(onPage.offered, "multisig").filter(
      (candidate) => candidate.id === "chewing.glass/multisig.approve"
    );
    if (approve === undefined) throw new Error("the registry offers no approve");

    const type: SlotType = {
      kind: "address",
      list: false,
      base: "address",
      labelKind: "multisig",
      unit: null,
    };
    const of: Step = { kind: "word", words: ["of"] };
    const steps = [...approve.phrase.steps, of, slotStep("multisig", "multisig", type)];
    const both = { ...approve, phrase: { ...approve.phrase, steps } };

    const [offered] = valuesRowActions(proposal, onPage, [both]);
    expect(offered?.placement.text).toBe("approve transaction #3 of team");
  });

  it("puts the caret at the end of a vote, which needs nothing more", () => {
    const approve = valuesRowActions(proposal, onPage).find(
      (offered) => offered.action.id === "chewing.glass/multisig.approve"
    );
    expect(approve?.placement.caret).toBe("approve transaction #3".length);
    expect(approve?.names).toBe(false);
    expect(parse(wordsOf(approve?.placement.text ?? ""), onPage).values).toEqual({
      transactionIndex: "#3",
    });
  });

  it("offers no action that needs a value that the row does not hold", () => {
    const ids = valuesRowActions(proposal, onPage).map((offered) => offered.action.id);
    expect(ids).not.toContain("chewing.glass/multisig.propose");
    expect(ids).not.toContain("chewing.glass/multisig.proposeAddMember");
  });
});
