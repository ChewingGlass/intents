// "Who it can pay" and "How much can leave": the governing scope's sends in one sentence each, and
// the controls that limit them. Each button writes the published story for every send in the page's
// bar, as one change.

import { Button } from "@solana/ui/button";

import { reachSentence } from "@/model/reach-sentence";
import { payReach, sendLimits } from "@/model/send-limits";
import { ScopeGuards } from "@/ScopeSettings";
import { LABELED_ONLY, LIMIT_SENDS } from "./commands";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

export function PaySections() {
  const page = useScopePage();
  if (page.catalog === undefined || page.held === undefined) return null;

  const rows = payReach(page.held, page.catalog);
  const limits = sendLimits(page.held, page.catalog);
  const anyone = rows.some((row) => row.reach === "anyone");
  const unlimited = rows.some((row) => row.reach === "anyone" || row.reach === "labeled");
  const editable = page.readOnly === null && page.governing === page.own;
  const labeled = page.wallet.book.length;

  return (
    <>
      <Section title="Who it can pay" state={reachSentence(rows, labeled)}>
        {editable && anyone && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.start(LABELED_ONLY)}
          >
            Only allow sends to labeled addresses
          </Button>
        )}
      </Section>
      <Section
        title="How much can leave"
        state={
          limits.length === 0
            ? "No limit on each send."
            : limits.map((line) => (
                <span key={line} className="block">
                  {line}
                </span>
              ))
        }
      >
        <ScopeGuards label="Spending caps" scope={page.governing} />
        {editable && unlimited && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.start(LIMIT_SENDS)}
          >
            Limit each send
          </Button>
        )}
      </Section>
    </>
  );
}
