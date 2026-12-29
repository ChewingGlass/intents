// "Who it can pay" and "How much can leave": the governing scope's sends in one sentence each, and
// the controls that limit them. A published restriction names one send, so each button writes the
// action for the first send that it does not limit yet in the page's bar.

import { Button } from "@solana/ui/button";

import { reachSentence } from "@/model/reach-sentence";
import { actionNames, actionValue } from "@/model/registry-values";
import { payReach, sendLimits } from "@/model/send-limits";
import { ScopeGuards } from "@/ScopeSettings";
import { contactsCommand, limitSendCommand } from "./commands";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

export function PaySections() {
  const page = useScopePage();
  if (page.catalog === undefined || page.held === undefined) return null;

  const rows = payReach(page.held, page.catalog);
  const limits = sendLimits(page.held, page.catalog);
  const open = rows.find((row) => row.reach === "anyone")?.action;
  const unlimited = rows.find((row) => row.reach === "anyone" || row.reach === "contacts")?.action;
  const names = actionNames(page.catalog);
  const named = (action: NonNullable<typeof open>) => names.get(action) ?? actionValue(action);
  const editable = page.readOnly === null && page.governing === page.own;
  const contacts = page.wallet.book.length;

  return (
    <>
      <Section title="Who it can pay" state={reachSentence(rows, contacts)}>
        {editable && open !== undefined && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.start(contactsCommand(named(open)))}
          >
            Only send to my contacts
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
        {editable && unlimited !== undefined && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.start(limitSendCommand(named(unlimited)))}
          >
            Limit each send
          </Button>
        )}
      </Section>
    </>
  );
}
