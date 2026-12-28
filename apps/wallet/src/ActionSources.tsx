// The registry's sources of actions, each on or off for the command bar, in the order that ranks
// them. A source's definitions are its own claims, so one that the person did not turn on offers no
// command. When two sources that are on publish one verb, the higher one reads a command first.

import { RiArrowDownLine, RiArrowUpLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Checkbox } from "@solana/ui/checkbox";
import { List } from "@solana/ui/list";

import { useEffect, useRef } from "react";

import { moved } from "@/devnet/organizations";
import { ACTION_SOURCES_HASH, ACTION_SOURCES_ID } from "./action-sources";

interface Props {
  /// Every source that the registry lists.
  listed: readonly string[];
  /// The sources that are on, the highest ranked first.
  enabled: readonly string[];
  onEnabled: (enabled: readonly string[]) => void;
}

export function ActionSources(props: Props) {
  const { enabled } = props;
  const section = useRef<HTMLElement>(null);
  const others = props.listed.filter((name) => !enabled.includes(name));
  const toggle = (name: string, on: boolean) =>
    props.onEnabled(on ? [...enabled, name] : enabled.filter((one) => one !== name));

  useEffect(() => {
    if (location.hash === ACTION_SOURCES_HASH) section.current?.scrollIntoView();
  }, []);

  return (
    <section ref={section} id={ACTION_SOURCES_ID} className="flex scroll-mt-md flex-col gap-xs">
      <h2 className="type-heading-xs text-strong">Action sources</h2>
      <p className="type-body-sm text-subtle">
        The command bar offers the actions of the sources that are on. A source's definitions are
        its own claims, so turn one on only when you trust it. When two sources publish the same
        verb, the higher source reads a command first. This choice is kept in this browser. It is
        not part of the onchain scope.
      </p>
      <List.Root aria-label="Action sources">
        {[...enabled, ...others].map((name) => {
          const at = enabled.indexOf(name);
          return (
            <List.Item key={name}>
              <List.Media>
                <Checkbox.Root
                  aria-label={`Offer the actions of ${name}`}
                  checked={at !== -1}
                  onCheckedChange={(checked) => toggle(name, checked)}
                >
                  <Checkbox.Indicator />
                </Checkbox.Root>
              </List.Media>
              <List.Content>
                <List.Title>{name}</List.Title>
                <List.Description>{at === -1 ? "Off" : `Rank ${at + 1}`}</List.Description>
              </List.Content>
              {at !== -1 && (
                <List.End>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={`Rank ${name} higher`}
                    disabled={at === 0}
                    onClick={() => props.onEnabled(moved(enabled, name, -1))}
                  >
                    <RiArrowUpLine aria-hidden />
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={`Rank ${name} lower`}
                    disabled={at === enabled.length - 1}
                    onClick={() => props.onEnabled(moved(enabled, name, 1))}
                  >
                    <RiArrowDownLine aria-hidden />
                  </Button>
                </List.End>
              )}
            </List.Item>
          );
        })}
      </List.Root>
    </section>
  );
}
