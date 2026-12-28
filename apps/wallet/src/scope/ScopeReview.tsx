// The review of one scope change: the text that the owner signs, planned by the service and
// checked by the page. A landed change reads the scope, the waiting change and the offer again.

import { useQueryClient } from "@tanstack/react-query";

import type { Landed } from "@/data";
import { ownGuardKey } from "@/devnet/guard-lockout";
import { OFFERED_KEY } from "@/devnet/queries";
import { scopeKey } from "@/devnet/scope";
import { type DelayedEdit, pendingChangeKey, rememberDelayedEdit } from "@/devnet/scope-change";
import { landScopeAction, planScopeAction, type ScopeAction } from "@/devnet/scope-edit";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { TextReview } from "@/TextReview";

/// `session` acts as another account than the page's, such as a new scoped bunker.
export function ScopeReview(props: {
  action: ScopeAction;
  landed: string;
  session?: Session;
  /// The edit of `action` that the scope's delay holds back.
  delayed?: DelayedEdit | null;
  onDone: () => void;
  onCancel: () => void;
  onLanded: (landed: Landed) => void;
}) {
  const current = useSession();
  const session = props.session ?? current;
  const queryClient = useQueryClient();
  const scope = session.wallet.scope.address;
  const rememberChange = async () => {
    if (props.delayed != null) await rememberDelayedEdit(scope, props.delayed);

    await queryClient.invalidateQueries({ queryKey: pendingChangeKey(scope) });
  };

  return (
    <TextReview
      queryKey={["scope-review", session.wallet.address, JSON.stringify(props.action)]}
      plan={async () => ({
        planned: await planScopeAction(session, props.action),
        lead: "You sign this message.",
        landed: props.landed,
      })}
      land={(planned) => landScopeAction(session, planned)}
      refusedLead="The change cannot run: "
      failedLead="The change failed: "
      onCancel={props.onCancel}
      onLanded={(landed) => {
        props.onLanded(landed);
        void queryClient.invalidateQueries({ queryKey: scopeKey(scope) });
        void queryClient.invalidateQueries({ queryKey: ["plan"] });
        void queryClient.invalidateQueries({ queryKey: OFFERED_KEY });
        void queryClient.invalidateQueries({ queryKey: ownGuardKey(scope) });
        void rememberChange();
        props.onDone();
      }}
    />
  );
}
