// The commands that a proposal can store, and the way to them from a multisig's page. The program
// runs a stored command later, without its author. So an action that makes a new account with its
// own signature cannot be stored.

import { type Action, actionsIn } from "#/model/actions";
import { roleOf } from "#/model/inputs";
import type { Offered } from "#/model/offered";

const makesSigner = (action: Action) =>
  action.definition.inputs.some((input) => roleOf(input).kind === "newKey");

export const storable = (actions: Action[]) => actions.filter((action) => !makesSigner(action));

/// Why a proposal cannot hold the action, or null.
export function storeProblem(action: Action): string | null {
  return makesSigner(action)
    ? `${action.phrase.verb} makes a new account that must sign, so a proposal cannot hold it`
    : null;
}

const startsWords = (text: string, start: string) => `${text} `.startsWith(`${start} `);

/// Why no proposal can hold the command that `typed` starts, or null.
export function typedStoreProblem(typed: string, offered: Offered): string | null {
  const command = typed.trim().toLowerCase();
  const actions = actionsIn(offered, "wallet").filter(({ phrase }) =>
    startsWords(command, phrase.verb)
  );
  const [problem = null] = storable(actions).length > 0 ? [] : actions.map(storeProblem);
  return problem;
}

/// The multisig action whose only slot is a command, such as "propose transaction".
function proposing(offered: Offered): Action | undefined {
  return actionsIn(offered, "multisig").find(({ phrase }) => {
    const slots = phrase.steps.flatMap((step) => (step.kind === "slot" ? [step] : []));
    return slots.length === 1 && slots.every((slot) => slot.type.kind === "intent");
  });
}

export interface ProposedCommand {
  /// The verb of the action that stores the command.
  verb: string;
  /// The command as the person typed it, or the verb that the typed text starts.
  command: string;
}

/// The commands of a wallet that `typed` starts, for a multisig's page, which runs them only
/// through a proposal.
export function proposedCommands(typed: string, offered: Offered): ProposedCommand[] {
  const wrapper = proposing(offered);
  const text = typed.trim();
  const lower = text.toLowerCase();
  if (wrapper === undefined || text === "") return [];

  const { verb } = wrapper.phrase;
  const verbs = storable(actionsIn(offered, "wallet")).map((action) => action.phrase.verb);
  const started = [...new Set(verbs.filter((one) => one.startsWith(lower)))];
  if (started.length > 0) return started.map((command) => ({ verb, command }));

  return verbs.some((one) => startsWords(lower, one)) ? [{ verb, command: text }] : [];
}
