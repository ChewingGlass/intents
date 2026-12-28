// "Spending caps": the guards of the bunker's own list, each with Remove, and the story that adds a
// cap. The story box turns on the scope guard with the bunker's own config and counter, so the
// bunker can still change and remove the guard (`devnet/guard-lockout.ts`).

import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useState } from "react";

import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { useScopePage } from "./scope-page-context";

const removal = (program: string): ProposedChange => ({
  title: "Remove the spending cap",
  edits: [{ kind: "removeGuard", program }],
  effect: ["Your bunker can then send without this cap."],
});

export function GuardRows(props: { locked: string | null }) {
  const page = useScopePage();
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const { guards } = page.own;

  return (
    <List.Item className="flex-col items-stretch">
      <List.Content className="min-w-0">
        <List.Title>Spending caps</List.Title>
        <List.Description>
          {guards.length === 0
            ? "None. A cap limits how much of a token leaves this bunker over time."
            : "A cap limits what leaves this bunker over time. How much can leave shows what each cap allows."}
        </List.Description>
      </List.Content>
      {props.locked === null && page.own.lock !== "frozen" && (
        <div className="flex flex-wrap gap-2xs">
          <Button size="xs" variant="secondary" onClick={() => page.startStory("let at most ")}>
            Add a cap
          </Button>
          {page.own.lock === "editable" &&
            guards.map(({ program }) => (
              <Button
                key={program}
                size="xs"
                variant="secondary"
                aria-label={`Remove the cap ${program}`}
                onClick={() => setProposed(removal(program))}
              >
                Remove this cap
              </Button>
            ))}
        </div>
      )}
      {proposed !== null && (
        <ChangeConfirm
          change={proposed}
          scope={page.own}
          onLanded={page.onLanded}
          onClose={() => setProposed(null)}
        />
      )}
    </List.Item>
  );
}
