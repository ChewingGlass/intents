// A registry listing for tests: solana.org with sends and the bunker's own scope and contact
// actions, chewing.glass with a swap, and ore.com with one stake action. The defaults allow
// solana.org only.

import type {
  InterfaceDefinition,
  ListedImplementation,
  ListedInterface,
  Registry,
  Restrictions,
} from "@intents/client/service";

import { type Catalog, catalogOf } from "@/model/publisher-catalog";

const ADDRESS = "11111111111111111111111111111111";

const index = (id: string, shown: string) => ({
  id,
  organization: id.split("/")[0] ?? "",
  name: id.split("/")[1] ?? "",
  address: ADDRESS,
  head: shown,
  updateAuthority: ADDRESS,
  versions: [],
  shown,
  deprecation: null,
  paused: false,
});

const listedInterface = (id: string, approveNewVersions = false): ListedInterface => ({
  ...index(id, "1.0.0"),
  approveNewVersions,
  approveAuthority: ADDRESS,
});

const RESTRICTED: Restrictions = {
  prohibited: ["US"],
  qualifiedOnly: [],
  requiresKyc: true,
  requiresKyb: false,
  geographicallyRestricted: true,
  protocolScreens: null,
};

const listedImplementation = (
  id: string,
  implementsId: string,
  restrictions: Restrictions | null = "notStated"
): ListedImplementation => ({
  ...index(id, "1.2.0"),
  interface: implementsId,
  approved: true,
  programName: (id.split("/")[1] ?? "").split(".")[0] ?? "",
  restrictions,
});

const address = (name: string) => ({ name, type: "address" });
const SENDER = { name: "from", type: "address", signer: true };
const MINT = { name: "mint", type: "mint" };
const AMOUNT = { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } };

const definition = (
  id: string,
  display: string,
  inputs: InterfaceDefinition["inputs"],
  postConditions: InterfaceDefinition["postConditions"] = []
) => ({ id, version: "1.0.0", inputs, outputs: [], display, postConditions });

const SENT = { outflow: { from: "{inputs.from}", mint: "{inputs.mint}", max: "{inputs.amount}" } };
const CLOSED = { closes: { from: "{inputs.from}", mint: "{inputs.mint}" } };
const BOUGHT = { inflow: { to: "{inputs.from}", mint: "{inputs.out}", min: "1" } };

export const TRANSFER = "solana.org/token.transfer";
export const TRANSFER_ALL = "solana.org/token.transferAll";
export const SWAP = "chewing.glass/token.swap";
export const WIDEN = "solana.org/scope.widen";
export const NARROW = "solana.org/scope.narrow";
export const LABELS_ADD = "solana.org/labels.add";
export const STAKE = "ore.com/stake.delegate";

const DEFINITIONS: InterfaceDefinition[] = [
  definition(
    TRANSFER,
    "Send {inputs.amount} {inputs.mint} to {inputs.to}",
    [SENDER, address("to"), MINT, AMOUNT],
    [SENT]
  ),
  definition(
    TRANSFER_ALL,
    "Send all {inputs.mint} to {inputs.to}",
    [SENDER, address("to"), MINT],
    [CLOSED]
  ),
  definition(
    SWAP,
    "Swap {inputs.amount} {inputs.mint} for {inputs.out}",
    [SENDER, MINT, AMOUNT, { name: "out", type: "mint" }],
    [SENT, BOUGHT]
  ),
  definition(WIDEN, "Add {inputs.entries} to scope {inputs.scope}", [address("scope")]),
  definition(NARROW, "Narrow scope {inputs.scope}", [address("scope")]),
  definition(LABELS_ADD, "Name {inputs.address} as {inputs.label}", [address("address")]),
  definition(STAKE, "Stake {inputs.amount} SOL with {inputs.vote}", [address("vote")]),
];

export const LISTING: Registry = {
  config: null,
  scopeDefaults: { rules: ["org:solana.org"], maximumAge: 300 },
  organizations: [
    {
      name: "solana.org",
      address: ADDRESS,
      authority: "So1ana11111111111111111111111111111111111111",
    },
    {
      name: "chewing.glass",
      address: ADDRESS,
      authority: "Auth1111111111111111111111111111111111111111",
    },
    {
      name: "ore.com",
      address: ADDRESS,
      authority: "Ore11111111111111111111111111111111111111111",
    },
  ],
  interfaces: DEFINITIONS.map((one) => listedInterface(one.id, one.id === SWAP)),
  implementations: [
    listedImplementation("solana.org/splToken.transfer", TRANSFER),
    listedImplementation("solana.org/splToken.transferAll", TRANSFER_ALL),
    listedImplementation("chewing.glass/orca.whirlpools.token.swap", SWAP),
    listedImplementation("solana.org/intents.scope.widen", WIDEN),
    listedImplementation("solana.org/intents.scope.narrow", NARROW),
    listedImplementation("solana.org/intents.labels.add", LABELS_ADD),
    listedImplementation("ore.com/stakeProgram.delegate", STAKE, RESTRICTED),
  ],
  circuits: [],
};

export const CATALOG: Catalog = catalogOf(LISTING, {
  interfaces: new Map(DEFINITIONS.map((one) => [one.id, one])),
  implementations: new Map([["ore.com/stakeProgram.delegate", { implements: `${STAKE}@^1` }]]),
});
