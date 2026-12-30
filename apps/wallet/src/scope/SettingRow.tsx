// One bunker-wide setting: its value in a sentence, what it protects against, and a button for each
// published action that changes it. A button writes the action in the page's bar, where the person
// fills its value and the preview says its consequence.

import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import type { ReactNode } from "react";

import { InfoHint } from "@/InfoHint";
import type { ScopeCommand } from "./commands";
import { useScopePage } from "./scope-page-context";

/// A button's words and the published action that it writes.
export interface SettingStart {
  label: string;
  command: readonly ScopeCommand[];
}

export function SettingRow(props: {
  title: string;
  value: ReactNode;
  protects: string;
  starts: readonly SettingStart[];
  /// Why the setting cannot change now, or `null`.
  locked: string | null;
}) {
  const page = useScopePage();

  return (
    <List.Item className="flex-col items-stretch">
      <List.Content className="min-w-0">
        <List.Title className="flex items-center gap-2xs">
          {props.title}
          <InfoHint label={`About: ${props.title}`}>{props.protects}</InfoHint>
        </List.Title>
        <List.Description className="wrap-anywhere text-strong">{props.value}</List.Description>
        {props.locked !== null && <List.Description>{props.locked}</List.Description>}
      </List.Content>
      {props.starts.length > 0 && props.locked === null && (
        <div className="flex flex-wrap gap-2xs">
          {props.starts.map((start) => (
            <Button
              key={start.label}
              size="xs"
              variant="secondary"
              onClick={() => page.start(start.command)}
            >
              {start.label}
            </Button>
          ))}
        </div>
      )}
    </List.Item>
  );
}
