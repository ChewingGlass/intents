// What a typing walk runs against: the registry's offer and the wallet, as plain JSON, so a fixture
// that the live mode records holds them. Maps go to JSON as lists of entries.

import type { InterfaceDefinition, LabelEntry } from "@sdp/intents-client/service";

import type { Offered, OfferedImplementation } from "#/model/offered";
import type { CommandWallet } from "#/model/wallet";

export interface WorldJson {
  /// Where the live mode read the world, such as `http://127.0.0.1:8790`.
  service: string;
  organizations: string[];
  definitions: InterfaceDefinition[];
  implementations: [string, OfferedImplementation[]][];
  lists: [string, LabelEntry[]][];
  wallet: Omit<CommandWallet, "offered">;
}

export interface World {
  offered: Offered;
  wallet: CommandWallet;
}

export function worldOf(json: WorldJson): World {
  const offered: Offered = {
    definitions: new Map(json.definitions.map((definition) => [definition.id, definition])),
    implementations: new Map(json.implementations),
    lists: new Map(json.lists),
    organizations: json.organizations,
  };

  return { offered, wallet: { ...json.wallet, offered } };
}

export function worldJson(service: string, offered: Offered, wallet: CommandWallet): WorldJson {
  const { offered: _, ...rest } = wallet;
  return {
    service,
    organizations: offered.organizations,
    definitions: [...offered.definitions.values()],
    implementations: [...offered.implementations].map(([id, list]) => [id, [...list]]),
    lists: [...offered.lists].map(([id, list]) => [id, [...list]]),
    wallet: rest,
  };
}
