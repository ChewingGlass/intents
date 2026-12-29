// "Spending caps": the guards of the bunker's own scope, each with Remove, the action that adds a
// cap, and the texts that turn the scope guard on once a cap is set. A cap does nothing until the
// scope names the guard, and the guard refuses every text without the vault's counter
// (`devnet/guard-lockout.ts`). Each button writes its action in the page's bar.

import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";

import { useOwnGuard } from "@/devnet/guard-lockout";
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
        <List.Title>Spending caps</List.Title>
        <List.Description>
          {guards.length === 0
            ? "None. A cap limits how much of a token leaves this bunker over time."
            : "A cap limits what leaves this bunker over time. How much can leave shows what each cap allows."}
        </List.Description>
        {off && (
          <List.Description>
            This bunker has caps, and its scope does not use them yet. Turn them on to make them
            count.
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
          {off && (
            <Button
              size="xs"
              variant="secondary"
              onClick={() => {
                const add = setting("addGuard", {
                  program: SCOPE_GUARD_PROGRAM,
                  config: guard.config,
                });
                const register = [guardAction("register", { wallet: guard.vault })];
                if (guard.counterExists) page.start(add);
                else page.start(register, add);
              }}
            >
              Turn on the caps
            </Button>
          )}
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
