// "Spending caps": the guards of the bunker's own list, each with what it enforces and Remove. A
// page cannot add a guard to a bunker's own list, because a guard that the bunker cannot configure
// would block its own removal.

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
            ? "None. Open a bunker with its own limits to cap what it sends."
            : "A cap limits what leaves this bunker over time. How much can leave shows what each cap allows."}
        </List.Description>
      </List.Content>
      {props.locked === null && page.own.lock === "editable" && (
        <div className="flex flex-wrap gap-2xs">
          {guards.map(({ program }) => (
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
