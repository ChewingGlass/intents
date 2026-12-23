// What the command bar offers of each open proposal: its form, the verbs that the vault can use on
// it now, and its description with the names that the page shows.

import type { ProposalOffer } from "@intents/command/model/wallet";

import type { MultisigAccount, Proposal, WalletState } from "@/data";
import { draftVerbs } from "@/model/draft-batch";
import { proposalVotes } from "@/model/votes";
import { namedText } from "@/names";

type Naming = Pick<WalletState, "book" | "offered" | "holdings" | "vault">;

function formOf(proposal: Proposal): ProposalOffer["form"] {
  if (proposal.batch !== null) return "batch";

  return proposal.configures === true ? "change" : "transaction";
}

/// The review of a batch is one that the vault can close once it recorded a transaction.
function verbsOf(proposal: Proposal, multisig: MultisigAccount, vault: string): string[] {
  const closes = (proposal.batch?.reviewed ?? 0) > 0;
  return [
    ...proposalVotes(proposal, multisig, vault),
    ...draftVerbs(proposal, multisig, vault),
    ...(closes ? ["close"] : []),
  ];
}

function offerOf(proposal: Proposal, multisig: MultisigAccount, wallet: Naming): ProposalOffer {
  const printed = proposal.reading.kind === "described" ? proposal.reading.addresses : [];

  return {
    form: formOf(proposal),
    verbs: verbsOf(proposal, multisig, wallet.vault),
    description: namedText(proposal.description, wallet, multisig.holdings, printed),
  };
}

export function withOffers(
  multisigs: readonly MultisigAccount[],
  wallet: Naming
): MultisigAccount[] {
  return multisigs.map((multisig) => ({
    ...multisig,
    proposals: multisig.proposals.map((proposal) => ({
      ...proposal,
      offer: offerOf(proposal, multisig, wallet),
    })),
  }));
}
