// "Publishers": every publisher that the registry lists, with whether this bunker allows it, what
// it adds, who controls it, and Allow or Remove, which write their action in the page's bar.

import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { changeWindow, usePendingChange, waitingChangeOf } from "@/devnet/scope-change";
import { InfoHint } from "@/InfoHint";
import { type CatalogPublisher, familiesText } from "@/model/publisher-catalog";
import { publisherStatus, statusText } from "@/model/publisher-status";
import { scopeRulesOf } from "@/model/scope-rule";
import { RestrictionsNote } from "@/RestrictionsNote";
import { allowPublisher, removeEntries, setting } from "./commands";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

const actionsText = (count: number) => (count === 1 ? "1 action" : `${count} actions`);

export function PublishersSection() {
  const page = useScopePage();
  const pending = usePendingChange(page.own);
  const waiting = pending == null ? null : waitingChangeOf(page.own.address, pending);
  const readyAt = pending == null ? null : changeWindow(pending, page.own.loosenDelayHours).readyAt;
  const scope = scopeRulesOf(page.governing);
  const publishers = page.catalog?.publishers ?? [];

  return (
    <Section
      title="Publishers"
      info="Publishers write the actions that a bunker can take. A bunker takes actions only from the publishers that it allows."
    >
      <List.Root aria-label="Publishers">
        {publishers.map((publisher) => (
          <PublisherRow
            key={publisher.name}
            publisher={publisher}
            status={publisherStatus(publisher, scope, waiting)}
            readyAt={readyAt}
          />
        ))}
      </List.Root>
      <Button
        size="sm"
        variant="ghost"
        className="self-start"
        onClick={() => page.start(setting("story.allowAction"))}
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
}) {
  const { publisher, status } = props;
  const page = useScopePage();
  const editable = page.readOnly === null && page.governing === page.own;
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
          {publisher.profile?.description !== undefined && (
            <InfoHint label={`About: ${publisher.name}`}>
              {`In its own words: ${publisher.profile.description}`}
            </InfoHint>
          )}
          <Badge tone={status.kind === "allowed" ? "success" : "neutral"}>{shownStatus}</Badge>
        </List.Title>
        <List.Description className="wrap-anywhere">
          {actionsText(publisher.providers.length)}
          {families === "" ? "." : `: ${families}.`}
        </List.Description>
        <List.Description className="wrap-anywhere">
          Controlled by <Address value={publisher.controller} />
        </List.Description>
        <RestrictionsNote providers={publisher.providers} />
      </List.Content>
      {editable && status.kind !== "waiting" && (
        <List.End>
          {status.kind === "allowed" ? (
            <Button
              size="xs"
              variant="secondary"
              onClick={() => page.start(removeEntries([`org:${publisher.name}`]))}
            >
              Remove
            </Button>
          ) : (
            <Button
              size="xs"
              disabled={page.own.lock !== "editable"}
              onClick={() => page.start(allowPublisher(publisher.name))}
            >
              Allow…
            </Button>
          )}
        </List.End>
      )}
    </List.Item>
  );
}
