// The open of a new bunker. A one-time create key signs the transaction, and the bunker's address
// derives from it. The page drops the key once the open lands.

import type { NewKey } from "@sdp/intents-command/fill/service";

import type { RelayedBunker } from "@/devnet/bunker";
import { NotWiredError } from "@/devnet/not-wired";
import type { OwnerSigner } from "@/devnet/owner";

/// Opens the bunker of `createKey` for `owner`. The owner signs the open text, and the create key
/// signs the transaction.
export async function openWithCreateKey(
  _owner: OwnerSigner,
  _createKey: NewKey
): Promise<RelayedBunker> {
  throw new NotWiredError("Opening a bunker with a create key");
}
