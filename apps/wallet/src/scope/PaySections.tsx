// "Who it can pay" and "How much can leave": the governing scope's sends in one sentence each, and
// the control that limits them. Both limits go through the story box, which shows their effect.

import { Button } from "@solana/ui/button";

import { payReach, type ReachRow, sendLimits } from "@/model/send-limits";
import { ScopeGuards } from "@/ScopeSettings";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

const titles = (rows: readonly ReachRow[]) => rows.map((row) => row.action.title).join(", ");

function reachSentence(rows: readonly ReachRow[], contacts: number): string {
  const anyone = rows.filter((row) => row.reach === "anyone");
  const limited = rows.filter((row) => row.reach === "limited");
  const toContacts = rows.filter((row) => row.reach === "contacts");
  if (anyone.length > 0) return `Anyone, with ${titles(anyone)}.`;
  if (limited.length > 0) return `Some addresses, as the limits of ${titles(limited)} say.`;
  if (toContacts.length > 0)
    return `Only your contacts (${contacts}). ${contacts === 0 ? "You have none yet, so this bunker cannot send." : ""}`.trim();

  return "Nobody. This bunker cannot send.";
}

export function PaySections() {
  const page = useScopePage();
  if (page.catalog === undefined || page.entries === undefined) return null;

  const rows = payReach(page.entries, page.catalog);
  const limits = sendLimits(page.entries, page.catalog);
  const anyone = rows.some((row) => row.reach === "anyone");
  const editable = page.readOnly === null && page.governing === page.own;
  const contacts = page.wallet.book.length;

  return (
    <>
      <Section title="Who it can pay" state={reachSentence(rows, contacts)}>
        {editable && anyone && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.startStory("only send to my contacts")}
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
        {editable && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.startStory("limit each send to ")}
          >
            Limit each send
          </Button>
        )}
      </Section>
    </>
  );
}
