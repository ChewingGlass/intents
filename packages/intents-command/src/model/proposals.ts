// The open proposals of a multisig: the slots that take one, and which verb can act on each.

import type { Proposal, ProposalForm } from "./wallet";

export const PROPOSAL_KIND = "proposal";
export const BATCH_KIND = "batch";

export interface ProposalVerb {
  /** The first word of the verb, such as `approve`. */
  word: string;
  forms: readonly ProposalForm[];
}

/// Whether a slot takes a proposal's number, which a person may write as "#8".
export const namesProposal = ({ labelKind }: { labelKind: string | null }): boolean =>
  labelKind === PROPOSAL_KIND || labelKind === BATCH_KIND;

/// The verbs that act on a batch before its votes open. The person often uses them right after the
/// batch lands, when the list of open proposals may not hold it yet.
const UNOPENED_VERBS: ReadonlySet<string> = new Set(["open", "add"]);

/// Whether the list of open proposals holds every proposal that the verb can act on.
export const listsEvery = (verb: ProposalVerb): boolean => !UNOPENED_VERBS.has(verb.word);

/// Whether the verb can act on the proposal now. A proposal whose state the wallet did not read
/// takes every verb.
export function takesVerb({ offer }: Proposal, verb: ProposalVerb): boolean {
  return (
    offer === undefined || (verb.forms.includes(offer.form) && offer.verbs.includes(verb.word))
  );
}
