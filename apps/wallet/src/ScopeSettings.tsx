// The guards of a scope with their caps, read from devnet, the warning about what a guard cannot
// measure, and the warning callout of the scope pages.

import type { GuardTarget } from "@intents/client/vector-create-review";
import { RiAlertFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { List } from "@solana/ui/list";
import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { describeUnknown } from "@/devnet/errors";
import { unguardedIntentsOf } from "@/devnet/guard-coverage";
import type { ScopeView } from "@/devnet/scope";
import { readGuardTexts } from "@/devnet/scope-guard";
import { unguardedWarning } from "@/model/guard-coverage";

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
        Guard <Address value={guard.program} /> with its config <Address value={guard.config} />.
        <SubtleLines lines={lines} />
      </span>
    </List.Item>
  );
}

/// Warns that the guard does not limit the intents of `rules` that write accounts it cannot measure.
export function GuardCoverage(props: { rules: readonly string[] }) {
  const read = useQuery({
    queryKey: ["guard-coverage", props.rules],
    queryFn: () => unguardedIntentsOf(props.rules),
    retry: false,
  });
  const warning = read.data === undefined ? null : unguardedWarning(read.data);

  return warning === null ? null : <Warning>{warning}</Warning>;
}

export function Warning(props: { children: ReactNode }) {
  return (
    <Alert.Root tone="warning">
      <RiAlertFill aria-hidden />
      <Alert.Description>{props.children}</Alert.Description>
    </Alert.Root>
  );
}
