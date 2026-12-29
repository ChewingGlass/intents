// The states at the top of the scope page: a change that waits, another key that controls the
// scope, a followed scope, and a frozen scope.

import { Address } from "@solana/ui/address";
import { useState } from "react";

import type { WaitingChange } from "@/devnet/scope-change";
import { PendingScopeChange } from "@/ScopeChange";
import { Warning } from "@/ScopeSettings";
import { CANCEL_CHANGE } from "./commands";
import { ScopeReview } from "./ScopeReview";
import { useScopePage } from "./scope-page-context";

/// Finishing signs the recorded intents again, because the registry runs only the change that it
/// recorded. Cancelling is a published action, so it goes through the page's bar.
function WaitingChangePanel() {
  const page = useScopePage();
  const [finishing, setFinishing] = useState<WaitingChange | null>(null);

  return (
    <PendingScopeChange
      scope={page.own}
      disabled={page.readOnly !== null}
      onFinish={setFinishing}
      onCancel={() => page.start(CANCEL_CHANGE)}
      review={
        finishing === null ? null : (
          <ScopeReview
            action={{ intents: finishing.intents }}
            landed={finishing.display}
            onLanded={page.onLanded}
            onCancel={() => setFinishing(null)}
            onDone={() => setFinishing(null)}
          />
        )
      }
    />
  );
}

export function ScopeBanners() {
  const { own, governing, wallet } = useScopePage();

  return (
    <>
      <WaitingChangePanel />
      {own.authority !== wallet.vault && (
        <Warning>
          <span className="wrap-anywhere">
            Set by <Address value={own.authority} />. Only that key can change what this bunker can
            do. Ask its owner to change it.
          </span>
        </Warning>
      )}
      {own.follows !== null && (
        <Warning>
          <span className="wrap-anywhere">
            This bunker follows the scope at <Address value={own.follows} />. That scope decides
            what it can do, withdrawals included.
            {governing.lock !== "frozen" && (
              <>
                {" "}
                <Address value={governing.authority} /> can change that scope, and a change can
                block every action of this bunker.
              </>
            )}
          </span>
        </Warning>
      )}
      {own.lock === "frozen" && (
        <Warning>
          This bunker's scope is frozen. Nothing about what it can do changes again.
        </Warning>
      )}
    </>
  );
}
