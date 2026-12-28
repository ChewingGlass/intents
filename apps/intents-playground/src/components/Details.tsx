import { Collapsible } from "@solana/ui/collapsible";
import type { ReactNode } from "react";

/// A summary line that opens to show more.
export function Details(props: { summary: ReactNode; defaultOpen?: boolean; children: ReactNode }) {
  return (
    <Collapsible.Root defaultOpen={props.defaultOpen ?? false}>
      <Collapsible.Trigger className="min-h-control-sm">{props.summary}</Collapsible.Trigger>
      <Collapsible.Panel>
        <div className="flex min-w-0 flex-col gap-xs pt-xs">{props.children}</div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}
