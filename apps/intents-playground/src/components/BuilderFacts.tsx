// The builder program of an implementation version, as the service reads it from the chain, and
// its verified-build status. The page parses both, because it links the source that a status names.

import {
  type BuilderPin,
  BuilderPinSchema,
  BuilderProgramSchema,
} from "@intents/client/builder-program";
import type { BuilderProgram, VerifiedBuild } from "@intents/client/service-types";
import { List } from "@solana/ui/list";
import { Quiet } from "@/components/Pending";
import { AddressRow, Row, Rows } from "@/components/Plan";
import { SourceVerifiedBadge } from "@/components/SourceVerifiedBadge";

const NO_SERVICE = "this cluster has no verification service";

/// The builder facts of a version answer, or `null` for a recipe without a builder.
export function BuilderFacts(props: { published: { builder?: unknown; builderPin?: unknown } }) {
  const builder = BuilderProgramSchema.nullable().safeParse(props.published.builder ?? null);
  const pin = BuilderPinSchema.nullable().safeParse(props.published.builderPin ?? null);

  if (!builder.success)
    return <Quiet>The service stated the builder program in an unknown form.</Quiet>;

  if (builder.data === null) return null;

  return <BuilderRows builder={builder.data} pin={pin.success ? pin.data : null} />;
}

function BuilderRows(props: { builder: BuilderProgram; pin: BuilderPin | null }) {
  const { deployment } = props.builder;

  return (
    <Rows label="Builder program">
      <AddressRow label="Builder program" address={props.builder.program} />
      {deployment === null ? (
        <Row label="Deployment" value="The program has no program data to read." />
      ) : (
        <>
          <Row label="Last deploy" value={`Slot ${deployment.deploySlot}`} />
          {deployment.upgrade.kind === "upgradeable" ? (
            <AddressRow label="Upgrade authority" address={deployment.upgrade.authority} />
          ) : (
            <Row label="Upgrade authority" value="None. The program is immutable." />
          )}
          <List.Item>
            <List.Content>
              <List.Label>Executable hash</List.Label>
              <span className="type-mono-xs text-subtle break-all">
                {deployment.executableHash}
              </span>
            </List.Content>
          </List.Item>
        </>
      )}
      {props.pin !== null && (
        <Row
          label="Pinned deploy"
          value={`Slot ${props.pin.deploymentSlot}${deployment !== null && deployment.deploySlot !== props.pin.deploymentSlot ? ", not the last deploy" : ""}`}
        />
      )}
      <VerifiedBuildRow status={props.builder.verifiedBuild} />
    </Rows>
  );
}

function VerifiedBuildRow({ status }: { status: VerifiedBuild }) {
  if (status.status === "unverified")
    return <Row label="Verified build" value="No verified build" />;

  if (status.status === "notChecked") {
    return (
      <List.Item>
        <List.Content>
          <List.Label>Verified build</List.Label>
          {status.reason !== NO_SERVICE && <List.Description>{status.reason}</List.Description>}
        </List.Content>
        <List.End>
          <List.Value>
            {status.reason === NO_SERVICE ? "Not checked on this cluster" : "Not checked"}
          </List.Value>
        </List.End>
      </List.Item>
    );
  }

  return (
    <List.Item>
      <List.Content>
        <List.Label>Verified build</List.Label>
        <span className="type-body-xs text-subtle wrap-anywhere">
          {status.repository}
          {status.commit === null ? "" : ` at ${status.commit}`}
        </span>
      </List.Content>
      <List.End>
        <SourceVerifiedBadge status={status} />
      </List.End>
    </List.Item>
  );
}
