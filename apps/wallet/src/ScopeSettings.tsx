// What the registry enforces for a scope, read from devnet: its rules with their limits, and its
// guards with their caps. A scope that follows another one shows those of the followed scope too.

import type { GuardTarget } from "@intents/client/vector-create-review";
import { RiAlertFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { describeUnknown } from "@/devnet/errors";
import { unguardedIntentsOf } from "@/devnet/guard-coverage";
import { readScope, type ScopeRule, type ScopeView, scopeKey } from "@/devnet/scope";
import { readGuardTexts } from "@/devnet/scope-guard";
import { limitTexts } from "@/devnet/scope-limits";
import { unguardedWarning } from "@/model/guard-coverage";

/// The limits of each rule, written from its interface. A rule without limits has no text.
function useLimitTexts(rules: readonly ScopeRule[]): Map<string, string[]> {
  const read = useQuery({
    queryKey: ["scope-limits", rules],
    queryFn: async () =>
      new Map(
        await Promise.all(
          rules.map(async ({ rule, limits }) => [rule, await limitTexts(rule, limits)] as const)
        )
      ),
    retry: false,
  });

  return read.data ?? new Map();
}

interface SettingsProps {
  label: string;
  scope: ScopeView;
}

export function ScopeRules({ label, scope }: SettingsProps) {
  const limits = useLimitTexts(scope.rules);
  if (scope.rules.length === 0)
    return <Card.Description>No rules, so the bunker runs no intent.</Card.Description>;

  return (
    <List.Root aria-label={label}>
      {scope.rules.map(({ rule }) => (
        <List.Item key={rule}>
          <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">
            {rule}
            <SubtleLines lines={limits.get(rule) ?? []} />
          </span>
        </List.Item>
      ))}
    </List.Root>
  );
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

/// The settings that the registry enforces in place of the follower's own.
export function FollowedScope(props: { address: string }) {
  const read = useQuery({
    queryKey: scopeKey(props.address),
    queryFn: () => readScope(props.address),
    retry: false,
  });
  if (read.isError)
    return (
      <Warning>The page cannot read the followed scope: {describeUnknown(read.error)}</Warning>
    );
  if (read.data === undefined) return null;

  return (
    <>
      <Card.Description>
        The followed scope enforces these rules, limits and guards.
      </Card.Description>
      {read.data.lock !== "frozen" && (
        <Warning>
          <Address value={read.data.authority} /> can change the followed scope. A change can stop
          every action of this bunker, a withdrawal included.
        </Warning>
      )}
      <ScopeRules label="Followed scope rules" scope={read.data} />
      <ScopeGuards label="Followed scope guards" scope={read.data} />
    </>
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
