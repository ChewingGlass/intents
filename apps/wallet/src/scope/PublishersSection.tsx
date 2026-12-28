// "Publishers": every publisher that the registry lists, with whether this bunker allows it, what
// it adds, who controls it, and Allow or Remove as one signed change each.

import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useState } from "react";

import { changeWindow, delayedEditOf, usePendingChange } from "@/devnet/scope-change";
import { type CatalogPublisher, familiesText } from "@/model/publisher-catalog";
import { publisherStatus, statusText } from "@/model/publisher-status";
import { restrictionsSummary } from "@/model/restrictions-summary";
import { ChangeConfirm, type ProposedChange } from "./ChangeConfirm";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

const actionsText = (count: number) => (count === 1 ? "1 action" : `${count} actions`);

export const allowPublisher = (name: string): ProposedChange => ({
  title: `Allow ${name}`,
  edits: [{ kind: "story", story: "allowPublisher", value: name, entry: `org:${name}` }],
  effect: [
    `Your bunker can then take any action that ${name} publishes, now or later.`,
    "Allow only a publisher that you trust. You still review and sign every action.",
  ],
});

const removePublisher = (name: string): ProposedChange => ({
  title: `Remove ${name}`,
  edits: [{ kind: "narrow", remove: [`org:${name}`] }],
  effect: [`Your bunker stops taking the actions of ${name} as soon as you sign.`],
});

export function PublishersSection() {
  const page = useScopePage();
  const [proposed, setProposed] = useState<ProposedChange | null>(null);
  const pending = usePendingChange(page.own);
  const waiting = pending == null ? null : delayedEditOf(page.own.address, pending);
  const readyAt = pending == null ? null : changeWindow(pending, page.own.loosenDelayHours).readyAt;
  const rules = page.governing.rules.map(({ rule }) => rule);
  const publishers = page.catalog?.publishers ?? [];

  return (
    <Section
      title="Publishers"
      state="Publishers write the actions that a bunker can take. Your bunker takes actions only from publishers that it allows."
    >
      {proposed !== null && (
        <ChangeConfirm
          change={proposed}
          scope={page.own}
          onLanded={page.onLanded}
          onClose={() => setProposed(null)}
        />
      )}
      <List.Root aria-label="Publishers">
        {publishers.map((publisher) => (
          <PublisherRow
            key={publisher.name}
            publisher={publisher}
            status={publisherStatus(publisher, rules, waiting)}
            readyAt={readyAt}
            onPropose={setProposed}
          />
        ))}
      </List.Root>
      <Button
        size="sm"
        variant="ghost"
        className="self-start"
        onClick={() => page.startStory("allow any provider of ")}
      >
        Allow something more specific
      </Button>
    </Section>
  );
}

function PublisherRow(props: {
  publisher: CatalogPublisher;
  status: ReturnType<typeof publisherStatus>;
  readyAt: number | null;
  onPropose: (change: ProposedChange) => void;
}) {
  const { publisher, status } = props;
  const page = useScopePage();
  const editable = page.readOnly === null && page.governing === page.own;
  const restrictions = restrictionsSummary(publisher.providers);
  const families = familiesText(publisher.providers, page.catalog?.actions ?? []);
  const shownStatus =
    status.kind === "waiting" && props.readyAt !== null
      ? `Allowed after ${new Date(props.readyAt * 1000).toLocaleString()}`
      : statusText(status);

  return (
    <List.Item className="flex-wrap">
      <List.Content className="min-w-0">
        <List.Title className="flex flex-wrap items-center gap-2xs">
          {publisher.profile?.displayName ?? publisher.name}
          <Badge tone={status.kind === "allowed" ? "success" : "neutral"}>{shownStatus}</Badge>
        </List.Title>
        {publisher.profile?.description !== undefined && (
          <List.Description>In its own words: {publisher.profile.description}</List.Description>
        )}
        <List.Description className="wrap-anywhere">
          {actionsText(publisher.providers.length)}
          {families === "" ? "." : `: ${families}.`}
        </List.Description>
        <List.Description className="wrap-anywhere">
          Controlled by <Address value={publisher.controller} />.
        </List.Description>
        {restrictions !== null && <List.Description>{restrictions}</List.Description>}
        {page.readOnly !== null && <List.Description>{page.readOnly}</List.Description>}
      </List.Content>
      {editable && status.kind !== "waiting" && (
        <List.End>
          {status.kind === "allowed" ? (
            <Button
              size="xs"
              variant="secondary"
              onClick={() => props.onPropose(removePublisher(publisher.name))}
            >
              Remove
            </Button>
          ) : (
            <Button
              size="xs"
              disabled={page.own.lock !== "editable"}
              onClick={() => props.onPropose(allowPublisher(publisher.name))}
            >
              Allow…
            </Button>
          )}
        </List.End>
      )}
    </List.Item>
  );
}
