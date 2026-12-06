import { RiMore2Line } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Menu } from "@solana/ui/menu";

import type { CommandContext } from "@/command/context";
import type { Placement } from "@/command/parse";
import { type RowAddress, rowActions } from "@/command/row-actions";
import { templateOf } from "@/command/template";
import type { Action } from "@/model/actions";
import { capitalized } from "@/model/inputs";

/// What a row needs to start a command for its address in the bar.
export interface RowCommands {
  context: CommandContext;
  onStart: (placement: Placement) => void;
}

/// An action by its verb. Two actions with one verb show their templates too.
function actionName(action: Action, actions: Action[]): string {
  const verb = capitalized(action.phrase.verb);
  const shared = actions.filter((other) => other.phrase.verb === action.phrase.verb).length > 1;
  return shared ? [verb, ...templateOf(action.phrase.steps)].join(" ") : verb;
}

/// A menu of the actions that the row's address fills. `hintLabel` also shows a quiet button for
/// the first action that names the address, for an address that the own book does not label.
export function RowActions(props: { row: RowAddress; commands: RowCommands; hintLabel: boolean }) {
  const actions = rowActions(props.row, props.commands.context);
  const all = actions.map((offered) => offered.action);
  const naming = props.hintLabel ? actions.find((offered) => offered.names) : undefined;
  if (actions.length === 0) return null;

  return (
    <div className="flex items-center gap-2xs">
      {naming !== undefined && (
        <Button
          size="xs"
          variant="ghost"
          className="text-subtle"
          onClick={() => props.commands.onStart(naming.placement)}
        >
          {capitalized(naming.action.phrase.verb)}
        </Button>
      )}
      <Menu.Root>
        <Menu.Trigger
          render={<Button size="xs" variant="ghost" aria-label="Actions" icon={<RiMore2Line />} />}
        />
        <Menu.Portal>
          <Menu.Positioner align="end">
            <Menu.Popup>
              {actions.map((offered) => (
                <Menu.Item
                  key={offered.action.id}
                  onClick={() => props.commands.onStart(offered.placement)}
                >
                  {actionName(offered.action, all)}
                </Menu.Item>
              ))}
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
    </div>
  );
}
