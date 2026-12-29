// The badge of a builder program whose deployed executable is a verified build of its source. It
// links the source at the verified commit when the repository is an `https://` URL.

import { SOURCE_VERIFIED_TEXT, sourceLink } from "@intents/client/builder-program";
import type { VerifiedBuild } from "@intents/client/service-types";
import { RiShieldCheckLine } from "@remixicon/react";
import { Badge } from "@solana/ui/badge";
import { Tooltip } from "@solana/ui/tooltip";
import { useId } from "react";

export type VerifiedSource = Extract<VerifiedBuild, { status: "verified" }>;

export function SourceVerifiedBadge(props: { status: VerifiedSource }) {
  const descriptionId = useId();
  const href = sourceLink(props.status.repository, props.status.commit);
  const badge = (
    <Badge size="sm" tone="success" variant="subtle" icon={<RiShieldCheckLine aria-hidden />}>
      Source verified
    </Badge>
  );
  const shared = { title: SOURCE_VERIFIED_TEXT, "aria-describedby": descriptionId };
  const trigger =
    href === null ? (
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the tab stop opens the tooltip by keyboard.
      <span tabIndex={0} className="inline-flex" {...shared}>
        {badge}
      </span>
    ) : (
      <a href={href} target="_blank" rel="noopener noreferrer" className="inline-flex" {...shared}>
        {badge}
      </a>
    );

  return (
    <Tooltip.Provider>
      <Tooltip.Root>
        <Tooltip.Trigger render={trigger} />
        <Tooltip.Portal>
          <Tooltip.Positioner>
            <Tooltip.Popup className="max-w-xs">{SOURCE_VERIFIED_TEXT}</Tooltip.Popup>
          </Tooltip.Positioner>
        </Tooltip.Portal>
      </Tooltip.Root>
      <span id={descriptionId} hidden>
        {SOURCE_VERIFIED_TEXT}
      </span>
    </Tooltip.Provider>
  );
}
