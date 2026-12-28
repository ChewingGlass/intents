import { describe, expect, it } from "vitest";
import { actionsIn, implementationName } from "#/model/actions";
import { phraseOf } from "#/model/grammar";
import { nameWords } from "#/model/inputs";
import { templateOf } from "#/template";
import { definition, OFFERED } from "#/test/definitions";

const phrase = (id: string, scope: "wallet" | "multisig" = "wallet") => {
  const organization = OFFERED.definitions.has(`solana.org/${id}`) ? "solana.org" : "chewing.glass";
  const found = phraseOf(definition(`${organization}/${id}`), OFFERED.definitions, scope);
  if (found === null) throw new Error(`no phrase for ${id}`);
  return found;
};

const template = (id: string, scope: "wallet" | "multisig" = "wallet") => {
  const found = phrase(id, scope);
  return [found.verb, ...templateOf(found.steps)].join(" ");
};

const options = (id: string) => phrase(id).options.map((option) => option.words.join(" "));

describe("grammar", () => {
  it("takes the verb and the slots from the display", () => {
    expect(template("token.transfer")).toBe("send <amount> <mint> to <to>");
    expect(template("token.transferAll")).toBe("send all <mint> to <to>");
    expect(template("token.close")).toBe("close <mint>");
    expect(template("stake.delegate")).toBe("stake <amount> sol with <validator>");
  });

  it("keeps required quote bounds in the named options", () => {
    expect(template("token.swap")).toBe("swap <amount> <sell> for <buy>");
    expect(template("collectible.mint")).toBe("mint collectible <name> with metadata <uri>");
    expect(template("token.create")).toBe(
      "create token <name> <symbol> with metadata <uri> and issue <supply>"
    );
  });

  it("offers optional inputs, defaults, unbound read inputs, and via as options", () => {
    expect(options("token.transfer")).toEqual(["memo", "via"]);
    expect(options("token.swap")).toEqual(["min out", "slippage bps", "via"]);
    expect(options("token.create")).toEqual([
      "decimals",
      "mint authority",
      "freeze authority",
      "mint rent",
      "max cost",
      "via",
    ]);
  });

  it("offers an implementation's own input once, after the interface's options", () => {
    const swap = definition("solana.org/token.swap");
    const implementations = OFFERED.implementations.get(swap.id) ?? [];
    const phrase = phraseOf(swap, OFFERED.definitions, "wallet", implementations);

    expect(phrase?.options.map((option) => option.words.join(" "))).toEqual([
      "min out",
      "slippage bps",
      "pool",
      "via",
    ]);
    expect(phrase?.options.find((option) => option.slot.key === "pool")).toMatchObject({
      fallback: "looked up for you",
      implementation: true,
    });
  });

  it("names an option by every word of its camelCase input name", () => {
    expect(nameWords("tokenA")).toEqual(["token", "a"]);
    expect(nameWords("minA")).toEqual(["min", "a"]);
    expect(nameWords("mintAuthority")).toEqual(["mint", "authority"]);
    expect(nameWords("memo")).toEqual(["memo"]);
  });

  it("fills the multisig from the scope, and moves the intent slot to the end", () => {
    expect(template("multisig.propose", "multisig")).toBe("propose transaction <transaction>");
    expect(template("multisig.approve", "multisig")).toBe(
      "approve transaction <transaction index>"
    );
  });

  it("drops the word that joined the moved intent to its batch", () => {
    expect(template("multisig.addToBatch", "multisig")).toBe(
      "add batch <transaction index> <transaction>"
    );
  });

  it("offers an action that names a multisig only on a multisig's page", () => {
    const ids = (scope: "wallet" | "multisig") =>
      actionsIn(OFFERED, scope).map((action) => action.id);
    expect(ids("multisig")).toContain("solana.org/multisig.approve");
    expect(ids("wallet")).not.toContain("solana.org/multisig.approve");
    expect(ids("wallet")).toContain("solana.org/multisig.create");
    expect(ids("wallet")).not.toContain("solana.org/token.swap.quote");
  });

  it("names an implementation without its interface's words", () => {
    expect(
      implementationName("chewing.glass/kamino.lend.vault.deposit", "solana.org/vault.deposit")
    ).toBe("kamino lend");
    expect(implementationName("solana.org/token2022.create", "solana.org/token.create")).toBe(
      "token2022"
    );
    expect(
      implementationName(
        "chewing.glass/metaplex.tokenMetadata.mint",
        "chewing.glass/collectible.mint"
      )
    ).toBe("metaplex token metadata");
  });
});
