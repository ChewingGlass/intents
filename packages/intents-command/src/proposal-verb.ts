// The forms of proposal that a multisig's verb acts on, from the words of the offered actions only.
// A proposal holds one transaction, one change of the multisig, or a batch. A verb such as "approve
// change" names one form. A verb whose first word has no action for another form takes that form
// too, so "reject transaction" also rejects a change.

import { type Action, actionsIn } from "#/model/actions";
import type { Offered } from "#/model/offered";
import { BATCH_KIND, type ProposalVerb } from "#/model/proposals";
import type { ProposalForm } from "#/model/wallet";

const FORMS: readonly ProposalForm[] = ["transaction", "change", "batch"];

const verbWords = (action: Action) => action.phrase.verb.toLowerCase().split(" ");

function namedForm(action: Action): ProposalForm {
  if (action.definition.inputs.some((input) => input.labelKind === BATCH_KIND)) return "batch";

  return verbWords(action).includes("change") ? "change" : "transaction";
}

export function proposalVerb(action: Action, offered: Offered): ProposalVerb {
  const [word = ""] = verbWords(action);
  const own = namedForm(action);
  if (own === "batch") return { word, forms: [own] };

  const others = actionsIn(offered, "multisig")
    .filter((other) => other.id !== action.id && verbWords(other)[0] === word)
    .map(namedForm);

  return { word, forms: FORMS.filter((form) => form === own || !others.includes(form)) };
}
