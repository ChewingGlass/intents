// "When changes take effect" and "Who controls this": the bunker-wide settings of the bunker's own
// list, one row each. The rare settings, which can lock a person out, sit behind a disclosure.

import { Address } from "@solana/ui/address";
import { Collapsible } from "@solana/ui/collapsible";
import { List } from "@solana/ui/list";

import type { ScopeView } from "@/devnet/scope";
import { SCOPE_LOCK_LABEL } from "@/devnet/scope";
import { durationText, estimatedText, useSlotTime } from "@/devnet/version-age";
import type { Catalog } from "@/model/publisher-catalog";
import { rulesPermit } from "@/model/scope-rule";
import { GuardRows } from "./GuardRows";
import { Section } from "./Section";
import { SettingRow } from "./SettingRow";
import { useScopePage } from "./scope-page-context";

const hours = (count: number) => (count === 1 ? "1 hour" : `${count} hours`);

const SECONDS_PER_HOUR = 3600;

/// A message lifetime in minutes below an hour, else in hours and days.
function lifetimeText(seconds: number): string {
  if (seconds >= SECONDS_PER_HOUR) return durationText(seconds);

  const minutes = Math.round(seconds / 60);

  return minutes === 1 ? "1 minute" : `${minutes} minutes`;
}

/// The lock refuses a change of the setting, or another key controls the list.
function lockedReason(scope: ScopeView, readOnly: string | null): string | null {
  if (readOnly !== null) return readOnly;

  return scope.lock === "frozen" ? "This bunker's list is frozen." : null;
}

/// The allowed actions that take a publisher's new versions without a new review.
function automaticUpdates(catalog: Catalog | undefined, rules: readonly string[]): string {
  const automatic =
    catalog?.actions.filter(
      (action) =>
        action.approveNewVersions &&
        action.providers.some((provider) => rulesPermit(rules, provider.candidate))
    ) ?? [];

  return automatic.length === 0
    ? "No allowed action takes new versions without a new review."
    : `${automatic.length === 1 ? "1 allowed action takes" : `${automatic.length} allowed actions take`} new versions without a new review: ${automatic.map((action) => action.title).join(", ")}.`;
}

export function TimingSection() {
  const { own, governing, catalog, readOnly } = useScopePage();
  const slotTime = useSlotTime();
  const locked = lockedReason(own, readOnly);
  const minimum = Number(own.minimumVersionAgeSeconds);
  const builder =
    slotTime === undefined || own.minimumBuilderAgeSlots === 0n
      ? ""
      : ` A builder update waits ${own.minimumBuilderAgeSlots} slots, ${estimatedText(own.minimumBuilderAgeSlots, slotTime)}.`;

  return (
    <Section
      title="When changes take effect"
      state={
        own.loosenDelayHours === 0
          ? "A change that allows more applies as soon as you sign it."
          : `A change that allows more waits ${hours(own.loosenDelayHours)}.`
      }
    >
      <List.Root aria-label="When changes take effect">
        <SettingRow
          title="Wait before allowing more"
          value={own.loosenDelayHours === 0 ? "Off" : hours(own.loosenDelayHours)}
          protects="Stops a thief with your key from allowing more at once. You get time to cancel."
          locked={locked}
          editors={[
            {
              story: "waitBeforeAllowingMore",
              blank: { name: "hours", label: "Hours", placeholder: "24" },
              title: (value) => `Wait ${value || "…"} hours before allowing more`,
            },
          ]}
        />
        <SettingRow
          title="Signed messages stay valid"
          value={`For at most ${lifetimeText(own.maximumAge)}`}
          protects="A message that you sign cannot run after this time."
          locked={locked}
          editors={[
            {
              story: "messageLifetime",
              blank: { name: "minutes", label: "Minutes", placeholder: "5" },
              title: (value) => `Let signed messages last ${value || "…"} minutes`,
            },
          ]}
        />
        <SettingRow
          title="Wait for new versions"
          value={minimum === 0 ? "Off" : `${durationText(minimum)}.${builder}`}
          protects="Your bunker keeps the older version until a new one is this old, so a publisher has time to stop a bad update."
          locked={locked}
          editors={[
            {
              story: "waitForNewVersions",
              blank: { name: "days", label: "Days", placeholder: "3" },
              title: (value) => `Wait ${value || "…"} days before using new versions`,
            },
          ]}
        />
        <SettingRow
          title="Automatic updates"
          value={automaticUpdates(
            catalog,
            governing.rules.map(({ rule }) => rule)
          )}
          protects="Each action's publisher decides this. Wait for new versions to give it time to stop a bad one."
          locked={null}
          editors={[]}
        />
      </List.Root>
    </Section>
  );
}

export function ControlSection() {
  const { own, readOnly, wallet } = useScopePage();
  const frozen = lockedReason(own, readOnly);

  return (
    <Section
      title="Who controls this"
      state={
        own.authority === wallet.vault ? (
          "This bunker controls its own list."
        ) : (
          <>
            <Address value={own.authority} /> controls this bunker's list.
          </>
        )
      }
    >
      <Collapsible.Root>
        <Collapsible.Trigger>Control, following and the lock</Collapsible.Trigger>
        <Collapsible.Panel>
          <List.Root aria-label="Who controls this" className="pt-xs">
            <SettingRow
              title="Who controls this list"
              value={
                own.authority === wallet.vault ? "This bunker" : <Address value={own.authority} />
              }
              protects={`Only this key can change what the bunker can do. The list's address is ${own.address}.`}
              locked={readOnly}
              editors={[
                {
                  story: "giveControl",
                  blank: { name: "controller", label: "Key or contact", placeholder: "Address" },
                  title: () => "Give control to this key",
                },
              ]}
            />
            <FollowRow locked={frozen} />
            <GuardRows locked={frozen} />
            <SettingRow
              title="Lock"
              value={SCOPE_LOCK_LABEL[own.lock]}
              protects="A lock stops changes for good. It cannot be undone."
              locked={frozen}
              editors={[
                ...(own.lock === "editable"
                  ? [
                      {
                        story: "allowLessOnly" as const,
                        blank: null,
                        title: () => "Only allow less from now on",
                      },
                    ]
                  : []),
                { story: "freeze", blank: null, title: () => "Freeze this bunker" },
              ]}
            />
          </List.Root>
        </Collapsible.Panel>
      </Collapsible.Root>
    </Section>
  );
}

function FollowRow(props: { locked: string | null }) {
  const { own } = useScopePage();

  return (
    <SettingRow
      title="Follow another list"
      value={own.follows === null ? "No" : <Address value={own.follows} />}
      protects="A company or a family can keep one list for several bunkers. Whoever controls that list then decides what this bunker can do, withdrawals included."
      locked={props.locked}
      editors={[
        {
          story: "follow",
          blank: { name: "list", label: "Address of the list", placeholder: "Address" },
          title: () => "Follow this list",
        },
        ...(own.follows === null
          ? []
          : [{ story: "stopFollowing" as const, blank: null, title: () => "Stop following" }]),
      ]}
    />
  );
}
