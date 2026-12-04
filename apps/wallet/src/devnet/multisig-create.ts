// A new Squads multisig, through `chewing.glass/multisig.create`. The vault creates it and pays its
// rent, so the owner signs the text like any other action. A new key that the page makes seeds the
// multisig's address and signs once.

import type { WalletState } from "@/data";
import type { FeePayer } from "@/devnet/fee-payer";
import { guaranteesOf } from "@/devnet/guarantees";
import { type IntentRequest, type Planned, plan } from "@/devnet/intent";
import { newKey } from "@/devnet/new-key";
import type { NewKey } from "@/devnet/send";
import { multisigAddress } from "@/devnet/squads";

export interface MultisigDraft {
  /** Every member, the vault first. */
  members: string[];
  threshold: number;
}

export interface PlannedCreate {
  planned: Planned;
  guarantees: string[];
  createKey: NewKey;
  multisig: string;
}

export async function planCreate(
  draft: MultisigDraft,
  wallet: WalletState,
  payer: FeePayer,
  lane: number
): Promise<PlannedCreate> {
  const createKey = await newKey();
  const multisig = await multisigAddress(createKey.address);
  const intent: IntentRequest = {
    interface: "chewing.glass/multisig.create@^1",
    implementation: "chewing.glass/squads.v4.create@^1",
    inputs: {
      creator: wallet.vault,
      createKey: createKey.address,
      members: draft.members,
      threshold: draft.threshold,
    },
  };
  const planned = await plan(intent, payer, { vault: wallet.vault, lane });
  const guarantees = await guaranteesOf(planned.intent, { multisig }, wallet);

  return { planned, guarantees, createKey, multisig };
}
