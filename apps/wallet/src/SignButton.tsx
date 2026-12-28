// Signs the ready command, as Enter does. The command bar and the foot of the preview each show
// one, so the action sits next to the numbers that it signs.

import { RiArrowRightLine, RiRefreshLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";

import { canSign } from "@/model/validity";
import type { Flow } from "./Flow";
import { REFRESH_LABEL } from "./Validity";

const SIGN_LABEL = { draft: "Sign", signing: "Signing…", landing: "Landing…", done: "Sign" };

/// `compact` shows an arrow on a phone while there is nothing to sign, so the box keeps its width.
/// A command that can be signed always shows its word.
export function SignButton(props: {
  flow: Flow;
  ready: boolean;
  compact: boolean;
  className?: string;
}) {
  const { flow } = props;
  const expired = props.ready && flow.validity?.kind === "expired";
  const refreshing = props.ready && flow.validity?.kind === "refreshing";
  const label = expired ? REFRESH_LABEL : refreshing ? "Refreshing…" : SIGN_LABEL[flow.phase];
  const signable = props.ready && flow.validity !== null && canSign(flow.validity);
  const iconOnly = props.compact && !signable;

  return (
    <Button
      size="lg"
      aria-label={label}
      disabled={!signable && !expired}
      onMouseDown={(event) => event.preventDefault()}
      onClick={expired ? flow.refresh : flow.sign}
      className={`shrink-0 ${iconOnly ? "max-sm:w-control-lg max-sm:px-0" : ""} ${props.className ?? ""}`}
    >
      <span className={iconOnly ? "max-sm:hidden" : ""}>{label}</span>
      {iconOnly &&
        (expired ? (
          <RiRefreshLine aria-hidden className="sm:hidden" />
        ) : (
          <RiArrowRightLine aria-hidden className="sm:hidden" />
        ))}
    </Button>
  );
}
