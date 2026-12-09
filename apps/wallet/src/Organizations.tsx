// The registry's organizations, each on or off for the command bar, in the order that ranks them.
// An organization's definitions are its own claims, so one that the person did not enable offers no
// command. When two enabled organizations publish one verb, the higher one reads a command first.

import { RiArrowDownLine, RiArrowUpLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Checkbox } from "@solana/ui/checkbox";
import { List } from "@solana/ui/list";

import { moved } from "@/devnet/organizations";
import { Page } from "./Shell";

interface Props {
  /// Every organization that the registry lists.
  listed: readonly string[];
  /// The enabled organizations, the highest ranked first.
  enabled: readonly string[];
  onEnabled: (enabled: readonly string[]) => void;
}

export function OrganizationsPage(props: Props) {
  const { enabled } = props;
  const others = props.listed.filter((name) => !enabled.includes(name));
  const toggle = (name: string, on: boolean) =>
    props.onEnabled(on ? [...enabled, name] : enabled.filter((one) => one !== name));

  return (
    <Page
      title="Organizations"
      description="The command bar offers the actions of the organizations that you turn on. An organization's definitions are its own claims, so turn one on only when you trust it. When two publish the same verb, the higher one reads a command first, and the other's name before the verb picks it."
    >
      <List.Root aria-label="Organizations">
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
    </Page>
  );
}
