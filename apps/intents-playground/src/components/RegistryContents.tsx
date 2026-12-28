import type { ListedImplementation, Registry } from "@intents/client/service";
import { Button } from "@solana/ui/button";
import type { ReactNode } from "react";
import { LoadFailure } from "@/components/LoadFailure";
import { Pending } from "@/components/Pending";
import { RegistryTree } from "@/components/RegistryTree";
import { treeState } from "@/registry-tree";

/// The registry's read, as the sidebar needs it.
export interface RegistryRead {
  data: Registry | undefined;
  error: Error | null;
  refetch: () => unknown;
}

export interface ContentsProps {
  registry: RegistryRead;
  query: string;
  selectedInterface: string | null;
  selectedImplementation: string | null;
  showUnapproved: boolean;
  onShowUnapproved: (show: boolean) => void;
  onClearQuery: () => void;
  onSelectInterface: (address: string) => void;
  onSelectImplementation: (implementation: ListedImplementation) => void;
}

/// A line in the sidebar where the tree would be, with the button that changes it.
function TreeNote(props: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex flex-col items-start gap-xs px-sm type-body-sm text-subtle whitespace-normal">
      {props.children}
      {props.action}
    </div>
  );
}

/// The registry tree, or why it is not there: the registry loads, fails to load, publishes
/// nothing, hides everything behind the approval filter, or holds nothing that the search matches.
export function RegistryContents(props: ContentsProps) {
  const registry = props.registry.data;

  if (registry === undefined) {
    return props.registry.error === null ? (
      <TreeNote>
        <Pending>Reading the registry…</Pending>
      </TreeNote>
    ) : (
      <div className="px-2xs">
        <LoadFailure
          what="The registry did not load."
          error={props.registry.error}
          onRetry={props.registry.refetch}
        />
      </div>
    );
  }

  const state = treeState(registry, props.query, props.showUnapproved);

  switch (state.kind) {
    case "tree":
      return <RegistryTree {...props} registry={registry} trees={state.trees} />;
    case "empty":
      return <TreeNote>Nothing is published yet.</TreeNote>;
    case "hidden":
      return (
        <TreeNote
          action={
            <Button size="sm" variant="secondary" onClick={() => props.onShowUnapproved(true)}>
              Show unapproved implementations
            </Button>
          }
        >
          {state.hidden === 1
            ? "1 unapproved implementation is hidden."
            : `${state.hidden} unapproved implementations are hidden.`}
        </TreeNote>
      );
    case "noMatch":
      return (
        <TreeNote
          action={
            <Button size="sm" variant="secondary" onClick={props.onClearQuery}>
              Clear the search
            </Button>
          }
        >
          Nothing matches “{state.query}”.
        </TreeNote>
      );
  }
}
