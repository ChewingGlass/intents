import type { CommandContext } from "@intents/command/context";
import type { Action } from "@intents/command/model/actions";
import { capitalized } from "@intents/command/model/inputs";
import type { Placement } from "@intents/command/parse";
import { type RowAction, type RowAddress, rowActions } from "@intents/command/row-actions";
import { templateOf } from "@intents/command/template";
import { RiMore2Line } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Menu } from "@solana/ui/menu";

import type { WalletState } from "@/data";
import { TOUCH_BUTTON } from "@/touch";

/// What a row needs to start a command for its address in the bar.
export interface RowCommands {
  context: CommandContext<WalletState>;
  onStart: (placement: Placement) => void;
}

/// An action by its verb. Two actions with one verb show their templates too.
function actionName(action: Action, actions: Action[]): string {
  const verb = capitalized(action.phrase.verb);
  const shared = actions.filter((other) => other.phrase.verb === action.phrase.verb).length > 1;
  return shared ? [verb, ...templateOf(action.phrase.steps)].join(" ") : verb;
}

/// A quiet button that starts the first action that names the row's address, as a label does. It
/// shows the action's verb unless `text` is given.
export function NamePrompt(props: { row: RowAddress; commands: RowCommands; text?: string }) {
  const naming = rowActions(props.row, props.commands.context).find((offered) => offered.names);
  if (naming === undefined) return null;

  return <NameButton naming={naming} commands={props.commands} text={props.text} />;
}

function NameButton(props: { naming: RowAction; commands: RowCommands; text?: string }) {
  return (
    <Button
      size="xs"
      variant="ghost"
      className={`text-subtle ${TOUCH_BUTTON}`}
      onClick={() => props.commands.onStart(props.naming.placement)}
    >
      {props.text ?? capitalized(props.naming.action.phrase.verb)}
    </Button>
  );
}

/// A menu of the actions that the row's address fills. `hintLabel` also shows a quiet button for
/// the first action that names the address, for an address that the own book does not label.
/// `nameable: false` leaves out the actions that name the address, for a row such as native SOL.
export function RowActions(props: {
  row: RowAddress;
  commands: RowCommands;
  hintLabel: boolean;
  nameable?: boolean;
}) {
  const actions = rowActions(props.row, props.commands.context).filter(
    (offered) => props.nameable !== false || !offered.names
  );
  const all = actions.map((offered) => offered.action);
  const naming = props.hintLabel ? actions.find((offered) => offered.names) : undefined;
  if (actions.length === 0) return null;

  return (
    <div className="flex items-center gap-2xs">
      {naming !== undefined && <NameButton naming={naming} commands={props.commands} />}
      <Menu.Root>
        <Menu.Trigger
          render={
            <Button
              size="xs"
              variant="ghost"
              aria-label="Actions"
              className={TOUCH_BUTTON}
              icon={<RiMore2Line />}
            />
          }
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
