// The states at the top of the scope page: a change that waits, another key that controls the
// scope, a followed scope, and a frozen scope.

import { Address } from "@solana/ui/address";
import { useState } from "react";

import { describeEdit, type ScopeEdit } from "@/devnet/scope-edit";
import { PendingScopeChange } from "@/ScopeChange";
import { Warning } from "@/ScopeSettings";
import { ScopeReview } from "./ScopeReview";
import { useScopePage } from "./scope-page-context";

function WaitingChange() {
  const page = useScopePage();
  const [edit, setEdit] = useState<ScopeEdit | null>(null);

  return (
    <PendingScopeChange
      scope={page.own}
      disabled={page.readOnly !== null}
      onPick={setEdit}
      review={
        edit === null ? null : (
          <ScopeReview
            action={{ edits: [edit] }}
            landed={
              edit.kind === "cancelChange" ? "Canceled the waiting change" : describeEdit(edit)
            }
            onLanded={page.onLanded}
            onCancel={() => setEdit(null)}
            onDone={() => setEdit(null)}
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
      <WaitingChange />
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
