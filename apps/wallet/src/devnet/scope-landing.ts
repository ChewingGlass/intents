// What the wallet does after a text that changed the bunker's own scope lands: it keeps the part
// that waits for the delay, so the scope page can finish it, and reads the scope, its waiting
// change, the offer and the guard again. Every surface of the command bar lands its texts here.

import { displayTitle } from "@intents/command/model/display-words";
import type { QueryClient } from "@tanstack/react-query";

import { ownGuardKey } from "@/devnet/guard-lockout";
import type { Planned } from "@/devnet/intent";
import { OFFERED_KEY } from "@/devnet/queries";
import { scopeKey } from "@/devnet/scope";
import { pendingChangeKey, rememberWaitingChange } from "@/devnet/scope-change";
import type { Session } from "@/devnet/session";

export async function afterScopeText(
  planned: Planned,
  session: Session,
  queryClient: QueryClient
): Promise<void> {
  if (planned.scope === undefined) return;

  const scope = session.wallet.scope.address;
  const { waiting } = planned.scope;
  if (waiting !== null)
    await rememberWaitingChange(scope, {
      display: displayTitle(planned.text.display),
      intents: planned.intents,
      added: waiting.added,
    }).catch(() => undefined);

  await Promise.all(
    [scopeKey(scope), pendingChangeKey(scope), OFFERED_KEY, ownGuardKey(scope)].map((queryKey) =>
      queryClient.invalidateQueries({ queryKey })
    )
  );
}
