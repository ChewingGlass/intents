// A registry listing for tests: chewing.glass with sends, a swap and the bunker's own scope and
// contact actions, and ore.com with one stake action that a default scope does not allow.

import type {
  InterfaceDefinition,
  ListedImplementation,
  ListedInterface,
  Registry,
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

const listedImplementation = (id: string, implementsId: string): ListedImplementation => ({
  ...index(id, "1.2.0"),
  interface: implementsId,
  approved: true,
  programName: (id.split("/")[1] ?? "").split(".")[0] ?? "",
  restrictions: null,
});

const address = (name: string) => ({ name, type: "address" });
const SENDER = { name: "from", type: "address", signer: true };
const MINT = { name: "mint", type: "mint" };
const AMOUNT = { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } };

const definition = (id: string, display: string, inputs: InterfaceDefinition["inputs"]) => ({
  id,
  version: "1.0.0",
  inputs,
  outputs: [],
  display,
  postConditions: [],
});

export const TRANSFER = "chewing.glass/token.transfer";
export const TRANSFER_ALL = "chewing.glass/token.transferAll";
export const SWAP = "chewing.glass/token.swap";
export const WIDEN = "chewing.glass/scope.widen";
export const NARROW = "chewing.glass/scope.narrow";
export const LABELS_ADD = "chewing.glass/labels.add";
export const STAKE = "ore.com/stake.delegate";

const DEFINITIONS: InterfaceDefinition[] = [
  definition(TRANSFER, "Send {inputs.amount} {inputs.mint} to {inputs.to}", [
    SENDER,
    address("to"),
    MINT,
    AMOUNT,
  ]),
  definition(TRANSFER_ALL, "Send all {inputs.mint} to {inputs.to}", [SENDER, address("to"), MINT]),
  definition(SWAP, "Swap {inputs.amount} {inputs.mint} for {inputs.out}", [
    SENDER,
    MINT,
    AMOUNT,
    { name: "out", type: "mint" },
  ]),
  definition(WIDEN, "Add {inputs.entries} to scope {inputs.scope}", [address("scope")]),
  definition(NARROW, "Narrow scope {inputs.scope}", [address("scope")]),
  definition(LABELS_ADD, "Name {inputs.address} as {inputs.label}", [address("address")]),
  definition(STAKE, "Stake {inputs.amount} SOL with {inputs.vote}", [address("vote")]),
];

export const LISTING: Registry = {
  config: null,
  scopeDefaults: null,
  organizations: [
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
    listedImplementation("chewing.glass/splToken.transfer", TRANSFER),
    listedImplementation("chewing.glass/splToken.transferAll", TRANSFER_ALL),
    listedImplementation("chewing.glass/orca.whirlpools.token.swap", SWAP),
    listedImplementation("chewing.glass/intents.scope.widen", WIDEN),
    listedImplementation("chewing.glass/intents.scope.narrow", NARROW),
    listedImplementation("chewing.glass/intents.labels.add", LABELS_ADD),
    listedImplementation("ore.com/stakeProgram.delegate", STAKE),
  ],
  circuits: [],
};

export const CATALOG: Catalog = catalogOf(LISTING, {
  interfaces: new Map(DEFINITIONS.map((one) => [one.id, one])),
  implementations: new Map([
    [
      "ore.com/stakeProgram.delegate",
      {
        implements: `${STAKE}@^1`,
        restrictions: {
          prohibited: ["US"],
          qualifiedOnly: [],
          requiresKyc: true,
          requiresKyb: false,
          geographicallyRestricted: true,
          protocolScreens: null,
        },
      },
    ],
  ]),
});
