// The scope changes that a page signs outside the command bar: the follow of a new scoped bunker,
// which acts as another bunker than the page's, and a waiting change, which a second signature of
// its recorded intents finishes. Each one is one text that runs its intents in one `execute`.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { fail } from "@/devnet/errors";
import { type Planned, planIntents, run, signPlanned } from "@/devnet/intent";
import type { Session } from "@/devnet/session";

/// What one signed text does to the session's scope: follow another scope, or run recorded intents.
export type ScopeAction = { follows: string } | { intents: readonly IntentRequest[] };

const FOLLOW = "scope.follow";

/// The intents of `action`, which the owner signs as one text.
export function actionIntents(session: Session, action: ScopeAction): IntentRequest[] {
  if ("intents" in action) return [...action.intents];

  return [
    {
      interface: `solana.org/${FOLLOW}@^1`,
      implementation: `solana.org/intents.${FOLLOW}@^1`,
      inputs: {
        scope: session.wallet.scope.address,
        authority: session.wallet.vault,
        follows: action.follows,
      },
    },
  ];
}

/// The text of `action` for the owner to review.
export async function planScopeAction(session: Session, action: ScopeAction): Promise<Planned> {
  const [first, ...rest] = actionIntents(session, action);
  if (first === undefined) return fail({ kind: "wallet", reason: "Choose a change first." });

  return planIntents([first, ...rest], session, []);
}

/// Signs the reviewed text and runs it. Answers the signature of the landed transaction.
export async function landScopeAction(session: Session, planned: Planned): Promise<string> {
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, []);

  return (
    ran.signatures.at(-1) ??
    fail({ kind: "wallet", reason: "The scope change did not go through. Try again." })
  );
}

/// Rules separated by spaces or commas, such as `org:solana.org`.
export function rulesOf(text: string): string[] {
  return text.split(/[\s,]+/).filter((rule) => rule !== "");
}

const RULE_FORM = /^(org|interface|impl):\S+$/;

/// Why `rules` cannot enter a scope, or `null`.
export function rulesProblem(rules: readonly string[]): string | null {
  const malformed = rules.find((rule) => !RULE_FORM.test(rule));

  return malformed === undefined
    ? null
    : `${malformed} is not a rule. A rule starts with org:, interface: or impl:.`;
}
