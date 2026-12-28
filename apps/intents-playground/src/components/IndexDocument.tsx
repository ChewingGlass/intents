// What the Interface and Implementation tabs show of an index: its authority, and its published
// document.

import type { Published, Registry } from "@intents/client/service";
import { Code, hexDump } from "@/components/Code";
import { LoadFailure } from "@/components/LoadFailure";
import { Pending, Quiet } from "@/components/Pending";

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
