// What the Interface and Implementation tabs show of an index: its authority, and its published
// document.

import { type DocumentKind, diffHash } from "@intents/client/registry-links";
import type { Published, Registry, VersionEntry } from "@intents/client/service";
import { Link } from "@solana/ui/link";
import { Code, hexDump } from "@/components/Code";
import { LoadFailure } from "@/components/LoadFailure";
import { Pending, Quiet } from "@/components/Pending";
import { Row } from "@/components/Plan";
import { previousVersion } from "@/definition-diff";

/// The default address means that the index follows its organization's authority.
const FOLLOWS_ORGANIZATION = "11111111111111111111111111111111";

export interface Authority {
  address: string;
  sub: string | undefined;
}

/// The authority that `address` names for an index of `organization`.
export function indexAuthority(
  address: string,
  organization: string,
  organizations: Registry["organizations"]
): Authority {
  const listed = organizations.find((entry) => entry.name === organization);

  return address === FOLLOWS_ORGANIZATION && listed !== undefined
    ? { address: listed.authority, sub: `the authority of ${organization}` }
    : { address, sub: undefined };
}

/// One version of an index, with a link to its changes since the previous version.
export function VersionRow(props: {
  kind: DocumentKind;
  id: string;
  entries: readonly VersionEntry[];
  entry: VersionEntry;
  status: string;
}) {
  const { version } = props.entry;
  const from = props.entry.removed ? null : previousVersion(props.entries, version);

  return (
    <Row
      label={`Version ${version}`}
      value={
        <span className="flex flex-col items-end gap-3xs">
          {props.status}
          {from !== null && (
            <Link
              href={diffHash({ kind: props.kind, id: props.id, versions: { from, to: version } })}
              className="type-body-xs"
            >
              Compare with previous version
            </Link>
          )}
        </span>
      }
    />
  );
}

/// The document as the service decompiles it, then its bytes as the registry holds them.
export function PublishedDocument(props: {
  noun: string;
  read: {
    data: Published<unknown> | undefined;
    error: Error | null;
    refetch: () => unknown;
  };
}) {
  const published = props.read.data;

  if (published === undefined) {
    return props.read.error === null ? (
      <Pending>Reading the version…</Pending>
    ) : (
      <LoadFailure
        what={`The ${props.noun} did not load.`}
        error={props.read.error}
        onRetry={props.read.refetch}
      />
    );
  }

  return (
    <>
      <Quiet>
        The {props.noun} as the service decompiles it from the registry, in the format of{" "}
        <code className="type-mono-inline">definitions</code>.
      </Quiet>
      <Code text={JSON.stringify(published.document, null, 2)} />
      <Quiet>The document as the registry holds it, {atob(published.bytes).length} bytes.</Quiet>
      <Code text={hexDump(published.bytes)} />
    </>
  );
}
