// The builder programs of a command in the X-ray: the deploy that the service read from the chain,
// and the verified-build status of its executable.

import type { StepBuilder, VerifiedBuild } from "@intents/client/service-types";
import { short } from "@intents/command/model/addresses";
import { SourceVerifiedBadge } from "@/SourceVerifiedBadge";

export function XRayBuilders(props: { builders: readonly StepBuilder[] }) {
  if (props.builders.length === 0) return null;

  return (
    <section aria-label="Builder programs" className="flex min-w-0 flex-col gap-xs">
      <h3 className="type-body-md-strong">Builder programs</h3>
      <ul className="flex flex-col gap-sm">
        {props.builders.map(({ implementation, builder }) => (
          <li key={implementation} className="flex min-w-0 flex-col gap-3xs type-body-sm">
            <span className="wrap-anywhere">
              {implementation} builds with {short(builder.program)}
            </span>
            {builder.deployment !== null && (
              <span className="type-body-xs text-subtle wrap-anywhere">
                Deployed at slot {builder.deployment.deploySlot} ·{" "}
                {builder.deployment.upgrade.kind === "upgradeable"
                  ? `upgradeable by ${short(builder.deployment.upgrade.authority)}`
                  : "immutable"}
              </span>
            )}
            <BuildStatus status={builder.verifiedBuild} />
          </li>
        ))}
      </ul>
    </section>
  );
}

function BuildStatus({ status }: { status: VerifiedBuild }) {
  if (status.status === "unverified")
    return <span className="type-body-xs text-subtle">No verified build</span>;

  if (status.status === "notChecked")
    return (
      <span className="type-body-xs text-subtle">Verified build not checked: {status.reason}</span>
    );

  return (
    <span className="flex flex-wrap items-center gap-x-xs gap-y-3xs type-body-xs wrap-anywhere">
      <SourceVerifiedBadge status={status} />
      <span className="text-subtle">
        {status.repository}
        {status.commit === null ? "" : ` at ${status.commit}`}
      </span>
    </span>
  );
}
