// The account that the composer acts as. It follows the page: a multisig's pages act as that
// multisig, and every other page acts as the bunker in use.

import type { Scope } from "@intents/command/context";

import type { WalletState } from "./data";
import type { Route } from "./Shell";

export interface Acting {
  scope: Scope;
  name: string;
}

export function actingOf(route: Route, wallet: WalletState, bunkerName: string): Acting {
  const bunker: Acting = { scope: { kind: "wallet" }, name: bunkerName };

  switch (route.page) {
    case "multisig":
    case "batch": {
      const multisig = wallet.multisigs.find((followed) => followed.address === route.address);
      return multisig === undefined
        ? bunker
        : { scope: { kind: "multisig", name: multisig.name }, name: multisig.name };
    }
    case "wallet":
    case "contacts":
    case "scope":
    case "rotation":
    case "wallets":
    case "join":
      return bunker;
  }
}
