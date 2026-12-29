// The classification of a change while the owner confirms it on the scope page, before the wallet
// plans its text. The check of the planned text classifies it again from the chain.

import { actionIntents, type ScopeEdit } from "@/devnet/scope-edit";
import type { Session } from "@/devnet/session";
import { classifyScopeText, type ScopeOutcome } from "@/model/scope-outcome";
import { scopeStateOf } from "@/model/scope-state";
import type { ScopePageState } from "./scope-page-context";

/// The outcome of `edits`, or `null` while the page reads the catalog and the entries, and for a
/// bunker that follows another list, whose entries the page does not hold as its own.
export function changeOutcome(
  page: ScopePageState,
  session: Session,
  edits: readonly ScopeEdit[]
): ScopeOutcome | null {
  const { own, held, catalog, wallet } = page;
  if (catalog === undefined || held === undefined || own !== page.governing) return null;

  const { vault } = session.wallet;
  const before = {
    own: { scope: own.address, vault },
    state: scopeStateOf(own, held),
    contacts: wallet.book.map(({ address }) => address).filter((address) => address !== vault),
    followed: new Map(),
  };

  return classifyScopeText(before, actionIntents(session, { edits }), catalog);
}
