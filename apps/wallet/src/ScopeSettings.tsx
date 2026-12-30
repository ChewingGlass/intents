// The guards of a scope with their caps, read from devnet, the warning about what a guard cannot
// measure, and the warning callout of the scope pages.

import { type GuardTarget, SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { RiAlertFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Collapsible } from "@solana/ui/collapsible";
import { List } from "@solana/ui/list";
import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useCatalog } from "@/devnet/catalog";
import { describeUnknown } from "@/devnet/errors";
import { unguardedIntentsOf } from "@/devnet/guard-coverage";
import type { ScopeView } from "@/devnet/scope";
import { readGuardTexts } from "@/devnet/scope-guard";
import { unguardedTitles, unguardedWarning } from "@/model/guard-coverage";

interface SettingsProps {
  label: string;
  scope: ScopeView;
}

function SubtleLines(props: { lines: readonly string[] }) {
  return props.lines.map((line) => (
    <span key={line} className="block text-subtle">
      {line}
    </span>
  ));
}

export function ScopeGuards({ label, scope }: SettingsProps) {
  if (scope.guards.length === 0) return null;

  return (
    <>
      <List.Root aria-label={label}>
        {scope.guards.map((guard) => (
          <Guard key={guard.program} guard={guard} />
        ))}
      </List.Root>
      <GuardCoverage rules={scope.rules.map(({ rule }) => rule)} />
    </>
  );
}

function Guard({ guard }: { guard: GuardTarget }) {
  const read = useQuery({
    queryKey: ["scope-guard", guard.program, guard.config],
    queryFn: () => readGuardTexts(guard),
    retry: false,
  });
  const lines = read.isError ? [describeUnknown(read.error)] : (read.data ?? []);

  return (
    <List.Item>
      <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">
        {guard.program === SCOPE_GUARD_PROGRAM ? (
          <>
            <span className="block">Spending guard</span>
            <SubtleLines lines={lines} />
            <Collapsible.Root>
              <Collapsible.Trigger className="type-body-xs">Guard accounts</Collapsible.Trigger>
              <Collapsible.Panel>
                <GuardAccounts guard={guard} />
              </Collapsible.Panel>
            </Collapsible.Root>
          </>
        ) : (
          <>
            <span className="block">Unknown guard</span>
            <GuardAccounts guard={guard} />
            <SubtleLines lines={lines} />
          </>
        )}
      </span>
    </List.Item>
  );
}

function GuardAccounts({ guard }: { guard: GuardTarget }) {
  return (
    <span className="block type-body-xs text-subtle">
      <span className="block">
        Program <Address value={guard.program} />
      </span>
      <span className="block">
        Config <Address value={guard.config} />
      </span>
    </span>
  );
}

/// Warns that the guard does not limit the intents of `rules` that write accounts it cannot measure.
export function GuardCoverage(props: { rules: readonly string[] }) {
  const read = useQuery({
    queryKey: ["guard-coverage", props.rules],
    queryFn: () => unguardedIntentsOf(props.rules),
    retry: false,
  });
  const catalog = useCatalog().data;
  const titles = read.data === undefined ? [] : unguardedTitles(read.data, catalog);
  const warning = unguardedWarning(titles);
  if (warning === null) return null;

  return (
    <Warning>
      {warning}
      <Collapsible.Root>
        <Collapsible.Trigger className="type-body-xs">Which actions</Collapsible.Trigger>
        <Collapsible.Panel>
          <span className="block wrap-anywhere">{titles.join(", ")}.</span>
        </Collapsible.Panel>
      </Collapsible.Root>
    </Warning>
  );
}

export function Warning(props: { children: ReactNode }) {
  return (
    <Alert.Root tone="warning">
      <RiAlertFill aria-hidden />
      <Alert.Description render={<div />}>{props.children}</Alert.Description>
    </Alert.Root>
  );
}
