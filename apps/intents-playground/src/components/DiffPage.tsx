// Two versions of one interface or implementation side by side, in the sections of
// `definition-diff.ts`. The page reads both versions from the service and computes the diff itself.

import { type DiffRoute, diffHash } from "@intents/client/registry-links";
import type { ListedIndex, Published, Registry } from "@intents/client/service";
import { useId } from "react";
import { ChoiceSelect } from "@/components/ChoiceSelect";
import { CODE_BOX } from "@/components/Code";
import { LoadFailure } from "@/components/LoadFailure";
import { Pending, Quiet } from "@/components/Pending";
import {
  type Change,
  definitionDiff,
  diffSummary,
  previousVersion,
  type SectionDiff,
  wordDiff,
} from "@/definition-diff";
import { usePublishedVersion } from "@/queries";

interface Versions {
  from: string;
  to: string;
}

/// The page's versions: the route's, else the version before the shown one and the shown one.
function versionsOf(route: DiffRoute, listed: ListedIndex): Versions | null {
  if (route.versions !== null) return route.versions;
  if (listed.shown === null) return null;

  const from = previousVersion(listed.versions, listed.shown);
  return from === null ? null : { from, to: listed.shown };
}

export function DiffPage(props: { route: DiffRoute; registry: Registry }) {
  const { route } = props;
  const listed =
    (route.kind === "interface" ? props.registry.interfaces : props.registry.implementations).find(
      (entry) => entry.id === route.id
    ) ?? null;
  const noun = route.kind === "interface" ? "interface" : "implementation";

  if (listed === null)
    return (
      <Quiet>
        The registry lists no {noun} {route.id}.
      </Quiet>
    );

  const versions = versionsOf(route, listed);
  const heading = (
    <div className="flex min-w-0 flex-col gap-2xs">
      <h1 className="type-heading-xl text-strong wrap-anywhere">Changes of {route.id}</h1>
      <p className="type-body-sm text-subtle">
        Compare two versions of this {noun}, in the order that matters when you sign.
      </p>
    </div>
  );

  if (versions === null) {
    return (
      <div className="flex max-w-(--container-prose) flex-col gap-md">
        {heading}
        <Quiet>This {noun} has one published version, so there is nothing to compare.</Quiet>
      </div>
    );
  }

  const choices = listed.versions
    .filter((entry) => !entry.removed)
    .map((entry) => ({ label: entry.version, value: entry.version }));
  const choose = (next: Versions) => {
    location.hash = diffHash({ ...route, versions: next });
  };

  return (
    <div className="flex min-w-0 flex-col gap-lg">
      {heading}
      <div className="grid max-w-xl grid-cols-2 gap-md max-sm:grid-cols-1">
        <ChoiceSelect
          label="From"
          choices={choices}
          value={versions.from}
          onChange={(from) => choose({ ...versions, from })}
        />
        <ChoiceSelect
          label="To"
          choices={choices}
          value={versions.to}
          onChange={(to) => choose({ ...versions, to })}
        />
      </div>
      <DiffBody route={route} versions={versions} />
    </div>
  );
}

function DiffBody(props: { route: DiffRoute; versions: Versions }) {
  const { kind, id } = props.route;
  const from = usePublishedVersion(kind, id, props.versions.from);
  const to = usePublishedVersion(kind, id, props.versions.to);
  const failed = from.error ?? to.error;

  if (failed !== null) {
    return (
      <LoadFailure
        what="A version did not load."
        error={failed}
        onRetry={() => {
          void from.refetch();
          void to.refetch();
        }}
      />
    );
  }

  if (from.data === undefined || to.data === undefined)
    return <Pending>Reading both versions…</Pending>;

  const sections = definitionDiff(compared(from.data), compared(to.data));

  return (
    <>
      <p role="status" className="type-body-md text-strong">
        {diffSummary(sections)}
      </p>
      {sections.map((section) => (
        <Section key={section.key} section={section} />
      ))}
    </>
  );
}

/// The fields of a version answer that the diff reads.
function compared(published: Published<unknown>) {
  return {
    document: published.document,
    tier: published.tier,
    ...(published.builderPin === undefined ? {} : { builderPin: published.builderPin }),
  };
}

function Section({ section }: { section: SectionDiff }) {
  const headingId = useId();

  return (
    <section aria-labelledby={headingId} className="flex min-w-0 flex-col gap-sm">
      <h2 id={headingId} className="type-heading-xs text-strong">
        {section.title}
      </h2>
      {section.changes.length === 0 ? (
        <Quiet>No change.</Quiet>
      ) : (
        <ul className="flex min-w-0 flex-col gap-md">
          {section.changes.map((change) => (
            <ChangeView key={`${change.kind} ${change.path}`} change={change} />
          ))}
        </ul>
      )}
    </section>
  );
}

const VERB: Record<Change["kind"], string> = {
  added: "Added",
  removed: "Removed",
  changed: "Changed",
};

function ChangeView({ change }: { change: Change }) {
  return (
    <li className="flex min-w-0 flex-col gap-2xs">
      <span className="type-body-sm text-subtle wrap-anywhere">
        {VERB[change.kind]} <code className="type-mono-inline">{change.path || "value"}</code>
      </span>
      <ChangedValue change={change} />
    </li>
  );
}

function ChangedValue({ change }: { change: Change }) {
  if (change.kind === "added") return <Value label="After" value={change.after} tone="added" />;
  if (change.kind === "removed")
    return <Value label="Before" value={change.before} tone="removed" />;
  if (typeof change.before === "string" && typeof change.after === "string")
    return <Words before={change.before} after={change.after} />;

  return (
    <div className="grid min-w-0 gap-xs md:grid-cols-2">
      <Value label="Before" value={change.before} tone="removed" />
      <Value label="After" value={change.after} tone="added" />
    </div>
  );
}

const MARKS = { added: "bg-success-muted", removed: "bg-danger-muted" };

function Value(props: { label: string; value: unknown; tone: "added" | "removed" }) {
  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      <span className="type-body-xs text-subtle">{props.label}</span>
      <pre className={`${CODE_BOX} whitespace-pre-wrap wrap-anywhere`}>
        <span className={MARKS[props.tone]}>{JSON.stringify(props.value, null, 2)}</span>
      </pre>
    </div>
  );
}

/// A text with its removed words struck through and its added words marked.
function Words(props: { before: string; after: string }) {
  return (
    <p className={`${CODE_BOX} whitespace-pre-wrap wrap-anywhere`}>
      {wordDiff(props.before, props.after).map((segment, position) => {
        const key = `${position} ${segment.kind}`;
        if (segment.kind === "same") return <span key={key}>{segment.text}</span>;
        if (segment.kind === "removed")
          return (
            <del key={key} className={`${MARKS.removed} line-through`}>
              {segment.text}
            </del>
          );

        return (
          <ins key={key} className={`${MARKS.added} no-underline`}>
            {segment.text}
          </ins>
        );
      })}
    </p>
  );
}
