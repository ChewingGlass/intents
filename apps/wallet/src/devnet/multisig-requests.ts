// The intents of a multisig's actions, with the bunker's vault as the member. A proposal takes the
// multisig's next transaction index, read when the page plans it. A vote names a stored transaction
// only: the service reads the stored intent from the transaction's first check.

import {
  type Action,
  actionOf,
  contact,
  multisigOf,
  proposalOf,
  type Slots,
  type WalletState,
} from "@/data";
import { fail } from "@/devnet/errors";
import { type IntentRequest, resolved } from "@/devnet/intent";
import { multisigState } from "@/devnet/multisig-reading";
import { units } from "@/devnet/quotes";
import { ALL_PERMISSIONS } from "@/devnet/squads";

/// The index that the multisig's next transaction takes.
export async function nextIndex(multisig: string): Promise<string> {
  const state = await multisigState(multisig);
  if (state === null)
    return fail({ kind: "notOnDevnet", reason: "The multisig is no longer on devnet." });

  return (state.transactionIndex + 1n).toString();
}

/// A payment from the multisig's vault 0, stated as a `token.transfer` intent that the proposal
/// stores. The registry picks the transfer's implementation for the token.
export async function proposeIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<IntentRequest | null> {
  const multisig = multisigOf(wallet, slots);
  const holding = multisig?.holdings.find((candidate) => candidate.symbol === slots.token);
  if (multisig === undefined || holding === undefined) return null;

  const [transfer, transactionIndex] = await Promise.all([
    resolved(
      {
        interface: actionOf("send").interface,
        inputs: {
          from: multisig.vault,
          to: contact(slots.recipient, wallet)?.address ?? slots.recipient,
          mint: holding.mint,
          amount: units(slots.amount, holding.decimals).toString(),
        },
      },
      { address: wallet.feePayer }
    ),
    nextIndex(multisig.address),
  ]);

  return {
    interface: action.interface,
    implementation: "chewing.glass/squads.v4.propose@^1",
    inputs: {
      member: wallet.vault,
      multisig: multisig.address,
      transactionIndex,
      transaction: transfer,
      expiresAt: /^\d+$/.test(slots.values.expiresAt ?? "") ? slots.values.expiresAt : null,
    },
  };
}

/// A config transaction that adds the member with every permission.
export async function addMemberIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<IntentRequest | null> {
  const multisig = multisigOf(wallet, slots);
  if (multisig === undefined) return null;

  return {
    interface: action.interface,
    implementation: "chewing.glass/squads.v4.proposeAddMember@^1",
    inputs: {
      member: wallet.vault,
      multisig: multisig.address,
      transactionIndex: await nextIndex(multisig.address),
      newMember: contact(slots.recipient, wallet)?.address ?? slots.recipient,
      permissions: ALL_PERMISSIONS,
    },
  };
}

/// An approval or an execution. A config proposal takes the config interface of the same vote.
export function voteIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): IntentRequest | null {
  const multisig = multisigOf(wallet, slots);
  const proposal = proposalOf(wallet, slots);
  if (multisig === undefined || proposal === undefined) return null;

  const verb = action.id === "execute" ? "execute" : "approve";
  const name = proposal.stored === "config" ? `${verb}Config` : verb;

  return {
    interface: `chewing.glass/multisig.${name}@^1`,
    implementation: `chewing.glass/squads.v4.${name}@^1`,
    inputs: {
      member: wallet.vault,
      multisig: multisig.address,
      transactionIndex: String(proposal.index),
    },
  };
}
