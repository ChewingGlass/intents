// The service that the command package prepares commands through: the intents service's `matches`
// and batched reads, the implementation documents that this browser keeps, and a fresh key for a
// new account.

import type { CommandService } from "@sdp/intents-command/fill/service";

import { service } from "@/devnet/config";
import { implementationDocument } from "@/devnet/documents";
import { mintDecimals } from "@/devnet/holdings";
import { newKey } from "@/devnet/new-key";
import { batchedRead } from "@/devnet/reads";
import { serviceCall } from "@/devnet/service-call";
import { resolveIntentAmounts } from "@/devnet/verifier";

export const commandService: CommandService = {
  matches: (interfaceId, version, body) =>
    serviceCall(() => service.matches(interfaceId, version, body)),
  read: batchedRead,
  implementationDocument,
  newKey,
  mintDecimals,
  resolveIntentAmounts,
  proposalRent: (multisig, transaction) =>
    serviceCall(() => service.proposalRent(multisig, transaction)),
};
