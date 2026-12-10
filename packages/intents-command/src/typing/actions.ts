// The table of typing walks: one or more for each action that the wallet offers. Each walk types
// what a person types and picks what a person picks. `open` lists the failures that a known issue
// of ISSUES.md explains, and `blocked` says why the test vault cannot plan the command.

import type { Scope } from "#/context";
import type { FailureKind } from "./verdicts";
import type { Keystroke } from "./walk";

/// Who owns the fix of an open issue.
export type Owner = "this branch" | "swap design" | "service" | "definitions";

export interface OpenIssue {
  issue: string;
  owner: Owner;
  kinds: FailureKind[];
}

export interface ActionWalk {
  name: string;
  interface: string;
  scope?: Scope;
  organizations: string[];
  keys: Keystroke[];
  command: string;
  values?: Readonly<Record<string, string>>;
  shows?: readonly string[];
  open?: OpenIssue[];
  blocked?: string;
}

const DEFAULT = ["chewing.glass"];
/// The bunker organization publishes the admin actions. A person adds it on the Registry page.
const WITH_BUNKER = ["chewing.glass", "bunker"];

const type = (text: string): Keystroke => ({ type: text });
const pick = (text: string): Keystroke => ({ pick: text });
const TAB: Keystroke = { tab: true };

/// The open issues of ISSUES.md that a walk shows.
const REFUSAL_LIST: OpenIssue = {
  issue: "I-5 no implementation applies, and the line lists each refusal",
  owner: "definitions",
  kinds: ["notActionable", "rawText"],
};
/// The saved world's interfaces predate spec 1.14's `rank`, so route selection opens `via`.
const UNRANKED_DEVNET: OpenIssue = {
  issue: "the devnet interface ranks no bound yet, so the person picks via before the bound",
  owner: "definitions",
  kinds: ["hiddenBound"],
};
const UNIT_WORD: OpenIssue = {
  issue: "I-6 a unit word after an amount whose mint is an output fills the next slot",
  owner: "definitions",
  kinds: ["notOffered", "deadEnd", "notPlanned"],
};

const MINT_AUTHORITY: OpenIssue = {
  issue: "I-29 the mint rows rank by mint authority once the implementations check it",
  owner: "definitions",
  kinds: ["wrongCommand"],
};

/// The registry walks whose plan names each implementation's refusal.
const refused = ["set-idl", "upgrade-program"];

// biome-ignore lint/security/noSecrets: a public devnet address.
const RECIPIENT = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";

export const WALKS: ActionWalk[] = [
  {
    name: "send-sol",
    interface: "chewing.glass/token.transfer",
    organizations: DEFAULT,
    keys: [type("se"), TAB, type("0.001 "), pick("sol"), type(`${RECIPIENT} `)],
    command: `send 0.001 sol to ${RECIPIENT}`,
  },
  {
    name: "pay-self",
    interface: "chewing.glass/token.payment",
    organizations: DEFAULT,
    keys: [type("exact payment of 0.001 sol to va"), TAB],
    command: "exact payment of 0.001 sol to vault 0",
    blocked: "the recipient is the vault that sends",
  },
  {
    name: "send-without-amount",
    interface: "chewing.glass/token.transfer",
    organizations: DEFAULT,
    keys: [type(`send sol to ${RECIPIENT} `)],
    command: `send sol to ${RECIPIENT}`,
    blocked: "the command states no amount",
  },
  {
    name: "send-to-self",
    interface: "chewing.glass/token.transfer",
    organizations: DEFAULT,
    keys: [type("send 0.001 sol to va"), TAB],
    command: "send 0.001 sol to vault 0",
    blocked: "the recipient is the vault that sends",
  },
  {
    name: "transfer-keyword",
    interface: "chewing.glass/token.transfer",
    organizations: DEFAULT,
    keys: [type(`transfer 0.001 sol to ${RECIPIENT}`), pick("send 0.001 sol")],
    command: `send 0.001 sol to ${RECIPIENT}`,
  },
  {
    name: "overlap-send-ranked",
    interface: "chewing.glass/token.transfer",
    organizations: ["chewing.glass", "team.test"],
    keys: [type(`send 0.001 sol to ${RECIPIENT} `)],
    command: `send 0.001 sol to ${RECIPIENT}`,
  },
  {
    name: "overlap-send-qualified",
    interface: "team.test/token.transfer",
    organizations: ["chewing.glass", "team.test"],
    keys: [type("se"), pick("team.test send"), type(`0.001 sol to ${RECIPIENT} `)],
    command: `team.test send 0.001 sol to ${RECIPIENT}`,
    blocked: "the fixture's second organization has no implementation",
  },
  {
    name: "send-all-bnkr",
    interface: "chewing.glass/token.transferAll",
    organizations: DEFAULT,
    keys: [type("send all "), pick("bnkr"), type(`${RECIPIENT} `)],
    command: `send all bnkr to ${RECIPIENT}`,
  },
  {
    name: "exact-payment",
    interface: "chewing.glass/token.payment",
    organizations: DEFAULT,
    keys: [type("exact payment of 0.001 "), pick("sol"), type(`${RECIPIENT} `)],
    command: `exact payment of 0.001 sol to ${RECIPIENT}`,
  },
  {
    name: "net-payment",
    interface: "chewing.glass/token.netPayment",
    organizations: DEFAULT,
    keys: [type("net payment of at least 0.001 "), pick("sol"), type(`${RECIPIENT} 0.002 `)],
    command: `net payment of at least 0.001 sol to ${RECIPIENT} 0.002`,
    blocked: "only a Token-2022 implementation serves a net payment, and SOL is no Token-2022 mint",
  },
  {
    name: "pay-all",
    interface: "chewing.glass/token.paymentAll",
    organizations: DEFAULT,
    keys: [type("pay all "), pick("bnkr"), type(`${RECIPIENT} 1 `)],
    command: `pay all bnkr to ${RECIPIENT} 1`,
  },
  {
    name: "swap-sol-for-devusdc",
    interface: "chewing.glass/token.swap",
    organizations: DEFAULT,
    keys: [type("swap 0.001 "), pick("sol"), pick("devusdc"), TAB, TAB],
    command: "swap 0.001 sol for devusdc pool orca sol/devusdc min out 0.022176",
  },
  {
    name: "swap-devusdc-for-sol",
    interface: "chewing.glass/token.swap",
    organizations: DEFAULT,
    keys: [type("swap 1 "), pick("devusdc"), pick("sol"), TAB, TAB],
    command: "swap 1 devusdc for sol pool orca sol/devusdc min out 0.044016601",
  },
  {
    name: "swap-usdc-for-sol",
    interface: "chewing.glass/token.swap",
    organizations: DEFAULT,
    keys: [type("swap 1 usdc for sol")],
    command: "swap 1 usdc for sol",
    values: { sell: "usdc", buy: "SOL" },
    blocked: "the test vault holds no USDC, so the sell slot says so and the command does not plan",
  },
  {
    name: "swap-sol-for-usdc",
    interface: "chewing.glass/token.swap",
    organizations: DEFAULT,
    keys: [type("swap 1 "), pick("sol"), pick("usdc"), TAB, TAB],
    command: "swap 1 sol for usdc pool orca sol/usdc min out 9.676756",
  },
  {
    name: "swap-sol-to-usdc",
    interface: "chewing.glass/token.swap",
    organizations: DEFAULT,
    keys: [type("swap 1 sol to "), pick("usdc"), TAB, TAB],
    command: "swap 1 sol for usdc pool orca sol/usdc min out 9.676756",
    values: { sell: "SOL", buy: "USDC" },
  },
  {
    name: "swap-tab-partial",
    interface: "chewing.glass/token.swap",
    organizations: DEFAULT,
    keys: [type("swap 1 us"), TAB],
    command: "swap 1 us",
    blocked: "the vault holds no USDC, so the sell slot offers no row for us",
  },
  {
    name: "burn-bnkr",
    interface: "chewing.glass/token.burn",
    organizations: DEFAULT,
    keys: [type("burn 1 "), pick("bnkr")],
    command: "burn 1 bnkr",
  },
  {
    name: "close-bnkr",
    interface: "chewing.glass/token.close",
    organizations: DEFAULT,
    keys: [type("close "), pick("bnkr")],
    command: "close bnkr",
  },
  {
    name: "create-token",
    interface: "chewing.glass/token.create",
    organizations: DEFAULT,
    keys: [type("create token Glass GLS https://example.com/glass.json 1000 "), TAB, TAB, TAB],
    command:
      "create token Glass GLS with metadata https://example.com/glass.json and mint 1000 via spl-token mint rent 540750 max cost 12618775",
    open: [UNRANKED_DEVNET],
  },
  {
    name: "issue-bnkr",
    interface: "chewing.glass/token.mint",
    organizations: DEFAULT,
    keys: [type("issue 1 "), pick("bnkr"), type(`to ${RECIPIENT} `)],
    command: `issue 1 bnkr to ${RECIPIENT}`,
  },
  {
    name: "launch-token",
    interface: "chewing.glass/token.launch",
    organizations: DEFAULT,
    keys: [type("launch token Glass GLS https://example.com/glass.json 0.01 "), pick("sol"), TAB],
    command:
      "launch token Glass GLS with metadata https://example.com/glass.json and buy for 0.01 sol min tokens 32563939980639",
  },
  {
    name: "stake-sol",
    interface: "chewing.glass/stake.delegate",
    organizations: DEFAULT,
    keys: [type("stake 1 "), pick("validator")],
    command: "stake 1 with 2f9C…gRVv",
  },
  {
    name: "stake-sol-with-unit",
    interface: "chewing.glass/stake.delegate",
    organizations: DEFAULT,
    keys: [type("stake 1 sol "), pick("validator")],
    command: "stake 1 sol validator",
    open: [UNIT_WORD],
  },
  {
    name: "stake-below-minimum",
    interface: "chewing.glass/stake.delegate",
    organizations: DEFAULT,
    keys: [type("stake 0.5 ")],
    command: "stake 0.5",
    shows: ["amount: "],
    blocked: "the amount is below the stake program's minimum",
  },
  {
    name: "deposit-unmatched-vault",
    interface: "chewing.glass/vault.deposit",
    organizations: DEFAULT,
    keys: [type("deposit 1 devusdc into ")],
    command: "deposit 1 devusdc into",
    blocked: "no listed vault takes devUSDC",
  },
  {
    name: "issue-ranks-mints",
    interface: "chewing.glass/token.mint",
    organizations: DEFAULT,
    keys: [type("issue 1 "), TAB],
    command: "issue 1 bnkr to",
    blocked: "the walk stops at the recipient",
    open: [MINT_AUTHORITY],
  },
  {
    name: "unstake",
    interface: "chewing.glass/stake.deactivate",
    organizations: DEFAULT,
    keys: [type("unstake ")],
    command: "unstake",
    blocked: "the vault holds no stake account",
  },
  {
    name: "liquid-stake-jito",
    interface: "chewing.glass/stake.liquid",
    organizations: DEFAULT,
    keys: [type("liq"), TAB, type("0.00001 "), type("j"), TAB, TAB],
    command: "liquid stake 0.00001 in jito min out 9653",
  },
  {
    name: "liquid-stake-jito-with-unit",
    interface: "chewing.glass/stake.liquid",
    organizations: DEFAULT,
    keys: [type("liquid stake 0.00001 sol in jito "), TAB],
    command: "liquid stake 0.00001 sol in jito min out",
    open: [UNIT_WORD],
  },
  {
    name: "liquid-stake-marinade",
    interface: "chewing.glass/stake.liquid",
    organizations: DEFAULT,
    keys: [type("liquid stake 0.01 "), pick("marinade"), TAB],
    command: "liquid stake 0.01 in marinade min out 9050933",
  },
  {
    name: "deposit-sol-kamino",
    interface: "chewing.glass/vault.deposit",
    organizations: DEFAULT,
    keys: [type("deposit 0.01 "), pick("sol"), pick("kamino lend sol"), TAB],
    command: "deposit 0.01 sol into kamino lend sol min shares 9900000",
  },
  {
    name: "withdraw-all-kamino",
    interface: "chewing.glass/vault.withdraw",
    organizations: DEFAULT,
    keys: [type("withdraw all "), pick("kamino lend usdc"), TAB],
    command: "withdraw all shares from kamino lend usdc min amount",
    blocked: "the vault holds no Kamino shares",
  },
  {
    name: "label-address",
    interface: "chewing.glass/labels.add",
    organizations: DEFAULT,
    keys: [type(`label ${RECIPIENT} `), type("as coinbase ")],
    command: `label ${RECIPIENT} as coinbase`,
  },
  {
    name: "forget-label",
    interface: "chewing.glass/labels.remove",
    organizations: DEFAULT,
    keys: [type("forget "), pick("vault 0")],
    command: "forget vault 0",
  },
  {
    name: "mint-collectible",
    interface: "chewing.glass/collectible.mint",
    organizations: DEFAULT,
    keys: [type("mint collectible Glass https://example.com/glass.json "), TAB, TAB],
    command:
      "mint collectible Glass with metadata https://example.com/glass.json via metaplex-token-metadata max price 14429000",
    open: [UNRANKED_DEVNET],
  },
  {
    name: "create-multisig",
    interface: "chewing.glass/multisig.create",
    organizations: DEFAULT,
    keys: [type(`create multisig of ${RECIPIENT}`), type(","), pick("vault 0"), type(" 1 ")],
    command: `create multisig of ${RECIPIENT}, vault 0 1`,
  },
  {
    name: "open-liquidity",
    interface: "chewing.glass/liquidity.open",
    organizations: DEFAULT,
    keys: [
      type("open liquidity position in "),
      pick("orca sol/devusdc"),
      type("0.01 "),
      pick("sol"),
      type("1 "),
      pick("devusdc"),
      type("50 500 "),
      TAB,
    ],
    command:
      "open liquidity position in orca sol/devusdc with at most 0.01 sol and 1 devusdc priced from 50 500 min position tokens 1",
  },
  ...[
    ["add-liquidity", "chewing.glass/liquidity.add", "add liquidity to "],
    ["retire-liquidity", "chewing.glass/liquidity.close", "retire liquidity position "],
    ["collect-fees", "chewing.glass/liquidity.collect", "collect fees and rewards of "],
    ["reduce-liquidity", "chewing.glass/liquidity.remove", "reduce liquidity of "],
  ].map(
    ([name = "", id = "", verb = ""]): ActionWalk => ({
      name,
      interface: id,
      organizations: DEFAULT,
      keys: [type(verb)],
      command: verb.trim(),
      blocked: "the vault holds no liquidity position",
    })
  ),
  ...[
    [
      "release-program",
      "chewing.glass/program.release",
      `release ${RECIPIENT} from ${RECIPIENT} with idl in ${RECIPIENT}`,
    ],
    ["set-idl", "chewing.glass/program.setIdl", `set idl of ${RECIPIENT} from ${RECIPIENT}`],
    ["upgrade-program", "chewing.glass/program.upgrade", `upgrade ${RECIPIENT} from ${RECIPIENT}`],
    [
      "registry-add-labels",
      "chewing.glass/registry.addLabels",
      `label ${RECIPIENT} as coinbase of kinds wallet in list assets of chewing.glass`,
    ],
    [
      "registry-approve",
      "chewing.glass/registry.approve",
      `approve implementation ${RECIPIENT} for ${RECIPIENT}`,
    ],
    [
      "create-organization",
      "chewing.glass/registry.createOrganization",
      `create organization glass with authority ${RECIPIENT}`,
    ],
    ["deprecate", "chewing.glass/registry.deprecate", `deprecate ${RECIPIENT}`],
    ["publish", "chewing.glass/registry.publish", `publish from ${RECIPIENT}`],
    ["registry-remove", "chewing.glass/registry.remove", `remove ${RECIPIENT}`],
    [
      "registry-remove-labels",
      "chewing.glass/registry.removeLabels",
      `remove labels of ${RECIPIENT} from list assets of chewing.glass`,
    ],
    ["set-admin", "chewing.glass/registry.setAdmin", `make ${RECIPIENT}`],
    [
      "set-approval-policy",
      "chewing.glass/registry.setApprovalPolicy",
      `set approval policy of ${RECIPIENT} to approve new versions yes`,
    ],
    [
      "set-authority",
      "chewing.glass/registry.setAuthority",
      `set authority update of ${RECIPIENT}`,
    ],
    ["set-head", "chewing.glass/registry.setHead", `set head to ${RECIPIENT}`],
    [
      "gate-organizations",
      "chewing.glass/registry.setOrganizationsGated",
      "let only registry admin create organizations yes",
    ],
    [
      "unapprove",
      "chewing.glass/registry.unapprove",
      `unapprove implementation ${RECIPIENT} for ${RECIPIENT}`,
    ],
    ["undeprecate", "chewing.glass/registry.undeprecate", `undeprecate ${RECIPIENT}`],
  ].map(
    ([name = "", id = "", command = ""]): ActionWalk => ({
      name,
      interface: id,
      organizations: DEFAULT,
      keys: [type(`${command} `)],
      command,
      ...(refused.includes(name) ? { blocked: "the vault holds no program buffer" } : {}),
    })
  ),
  {
    name: "set-bunker-owner",
    interface: "bunker/owner.set",
    organizations: WITH_BUNKER,
    keys: [type(`set bunker owner to ${RECIPIENT} `)],
    command: `set bunker owner to ${RECIPIENT}`,
  },
  {
    name: "narrow-scope",
    interface: "bunker/scope.narrow",
    organizations: WITH_BUNKER,
    keys: [type("narrow scope by chewing.glass/token.transfer ")],
    command: "narrow scope by chewing.glass/token.transfer",
  },
  {
    name: "widen-scope",
    interface: "bunker/scope.widen",
    organizations: WITH_BUNKER,
    keys: [type("widen scope by chewing.glass/token.transfer ")],
    command: "widen scope by chewing.glass/token.transfer",
  },
  {
    name: "configure-lifetime",
    interface: "bunker/settings.configure",
    organizations: WITH_BUNKER,
    keys: [type("set maximum message lifetime to 600 ")],
    command: "set maximum message lifetime to 600",
    values: { maxMessageAgeSeconds: "600" },
  },
  {
    name: "add-vault",
    interface: "bunker/vault.add",
    organizations: WITH_BUNKER,
    keys: [type("add vault 1 ")],
    command: "add vault 1",
  },
  ...[
    ["approve-transaction", "chewing.glass/multisig.approve", "approve transaction 1"],
    ["approve-change", "chewing.glass/multisig.approveConfig", "approve change 1"],
    ["cancel-transaction", "chewing.glass/multisig.cancel", "cancel transaction 1"],
    ["execute-transaction", "chewing.glass/multisig.execute", "execute transaction 1"],
    ["execute-change", "chewing.glass/multisig.executeConfig", "execute change 1"],
    [
      "propose-transaction",
      "chewing.glass/multisig.propose",
      `propose transaction send 0.001 sol to ${RECIPIENT}`,
    ],
    [
      "propose-add-member",
      "chewing.glass/multisig.proposeAddMember",
      `propose adding ${RECIPIENT}`,
    ],
    [
      "propose-remove-member",
      "chewing.glass/multisig.proposeRemoveMember",
      `propose removing ${RECIPIENT}`,
    ],
    ["propose-threshold", "chewing.glass/multisig.proposeThreshold", "propose threshold 2"],
    ["propose-time-lock", "chewing.glass/multisig.proposeTimeLock", "propose time lock of 60"],
    ["reject-transaction", "chewing.glass/multisig.reject", "reject transaction 1"],
  ].map(
    ([name = "", id = "", command = ""]): ActionWalk => ({
      name,
      interface: id,
      scope: { kind: "multisig", name: "ops" },
      organizations: DEFAULT,
      keys: [type(`${command} `)],
      command,
      open: [REFUSAL_LIST],
      blocked: "the test vault belongs to no multisig",
    })
  ),
];
