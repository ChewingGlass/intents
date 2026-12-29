import type { ListedInterface, Registry } from "@intents/client/service";
import { indexAuthority, PublishedDocument, VersionRow } from "@/components/IndexDocument";
import { Quiet } from "@/components/Pending";
import { AddressRow, Rows } from "@/components/Plan";
import { useInterfaceVersion } from "@/queries";

/// The selected interface: its index, and its definition as the registry holds it.
export function InterfaceTab({
  listed,
  organizations,
}: {
  listed: ListedInterface | null;
  organizations: Registry["organizations"];
}) {
  const read = useInterfaceVersion(listed?.id ?? null, listed?.shown ?? null);

  if (listed === null) {
    return <Quiet>Select an interface to see its definition.</Quiet>;
  }

  const update = indexAuthority(listed.updateAuthority, listed.organization, organizations);
  const approve = indexAuthority(listed.approveAuthority, listed.organization, organizations);

  return (
    <>
      <div className="flex min-w-0 flex-col gap-2xs">
        <h2 className="type-body-md-strong text-strong wrap-anywhere">{listed.id}</h2>
        <p className="type-body-sm text-subtle">
          {listed.shown} · {listed.approveNewVersions ? "approves" : "does not approve"} new
          versions of approved implementations
        </p>
      </div>
      <Rows label="Interface index">
        <AddressRow label="Index" address={listed.address} />
        <AddressRow label="Update authority" address={update.address} sub={update.sub} />
        <AddressRow label="Approve authority" address={approve.address} sub={approve.sub} />
        {listed.versions.map((entry) => (
          <VersionRow
            key={entry.version}
            kind="interface"
            id={listed.id}
            entries={listed.versions}
            entry={entry}
            status={entry.removed ? "removed" : "published"}
          />
        ))}
      </Rows>
      {listed.shown === null ? (
        <Quiet>No version of this interface is published.</Quiet>
      ) : (
        <PublishedDocument noun="interface" read={read} />
      )}
    </>
  );
}
