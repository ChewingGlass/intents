// "Spending caps": the guards of the bunker's own scope, each with Remove, and the action that adds
// a cap. A cap action is one step: it also creates the guard's config and the vault's counter, and
// turns the scope guard on, where they are missing. Each button writes its action in the page's bar.

import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useOwnGuard } from "@/devnet/guard-lockout";
import { InfoHint } from "@/InfoHint";
import { guardAction, setting } from "./commands";
import { useScopePage } from "./scope-page-context";

export function GuardRows(props: { locked: string | null }) {
  const page = useScopePage();
  const { guards } = page.own;
  const guard = useOwnGuard(page.own.address, page.wallet.vault).data;
  const named = guards.some(({ program }) => program === SCOPE_GUARD_PROGRAM);
  const off = guard !== undefined && guard.stored !== null && !named;

  return (
    <List.Item className="flex-col items-stretch">
      <List.Content className="min-w-0">
        <List.Title className="flex items-center gap-2xs">
          Spending caps
          <InfoHint label="About: Spending caps">
            A cap limits how much of a token leaves this bunker over time.
          </InfoHint>
        </List.Title>
        <List.Description className="text-strong">
          {guards.length === 0 ? "None" : "On. How much can leave shows each cap."}
        </List.Description>
        {off && (
          <List.Description>
            Its caps are off. Add or change a cap to turn them on.
          </List.Description>
        )}
      </List.Content>
      {props.locked === null && page.own.lock !== "frozen" && (
        <div className="flex flex-wrap gap-2xs">
          <Button
            size="xs"
            variant="secondary"
            onClick={() => page.start([guardAction("limitOutflow")])}
          >
            Add a cap
          </Button>
          {page.own.lock === "editable" &&
            guards.map(({ program }) => (
              <Button
                key={program}
                size="xs"
                variant="secondary"
                aria-label={`Remove the cap ${program}`}
                onClick={() => page.start(setting("removeGuard", { program }))}
              >
                Remove this cap
              </Button>
            ))}
        </div>
      )}
    </List.Item>
  );
}
