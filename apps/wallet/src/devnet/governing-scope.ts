// The scope that decides what a bunker can do: its own scope, or the scope that its own scope
// follows. The registry reads one level only, because the followed scope governs its own principal.

import { useQuery } from "@tanstack/react-query";

import { readScope, type ScopeView, scopeKey } from "@/devnet/scope";
import type { Session } from "@/devnet/session";

export type GoverningScope =
  | { kind: "loading" }
  | { kind: "failed"; error: unknown; retry: () => void }
  | { kind: "own"; own: ScopeView }
  | { kind: "followed"; own: ScopeView; followed: ScopeView };

export function useGoverningScope(session: Session): GoverningScope {
  const address = session.wallet.scope.address;
  const own = useQuery({ queryKey: scopeKey(address), queryFn: () => readScope(address) });
  const follows = own.data?.follows ?? null;
  const followed = useQuery({
    queryKey: scopeKey(follows ?? ""),
    queryFn: () => readScope(follows ?? ""),
    enabled: follows !== null,
  });

  const failed = own.error ?? (follows === null ? null : followed.error);
  if (failed !== null)
    return {
      kind: "failed",
      error: failed,
      retry: () => {
        void own.refetch();
        if (follows !== null) void followed.refetch();
      },
    };

  if (own.data === undefined) return { kind: "loading" };
  if (follows === null) return { kind: "own", own: own.data };

  return followed.data === undefined
    ? { kind: "loading" }
    : { kind: "followed", own: own.data, followed: followed.data };
}

/// The scope whose entries the registry checks, once it is read.
export function governingView(scope: GoverningScope): ScopeView | undefined {
  switch (scope.kind) {
    case "loading":
    case "failed":
      return undefined;
    case "own":
      return scope.own;
    case "followed":
      return scope.followed;
    default:
      return scope satisfies never;
  }
}
