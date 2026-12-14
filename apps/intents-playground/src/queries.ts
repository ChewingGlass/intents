// What the playground reads from the service and the local wallet, as react-query queries. Each
// query's key names what it reads, so a component asks for data and never fetches it by hand.

import { type Connected, connectedWallet } from "@sdp/intents-client/browser-wallet";
import {
  type InterfaceDefinition,
  interfaceForm,
  type Published,
  ServiceError,
} from "@sdp/intents-client/service";
import {
  keepPreviousData,
  QueryClient,
  type QueryKey,
  queryOptions,
  type UseQueryResult,
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { api } from "@/api";
import { type Suggestion, suggestionsOf } from "@/labels";
import { NATIVE_DECIMALS, NATIVE_MINT } from "@/names";
import { pageRpc } from "@/rpc";

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: { retry: false, refetchOnWindowFocus: false, staleTime: Number.POSITIVE_INFINITY },
  },
});

/// The indexer reads a landed transaction a moment after it lands, so the ring reads again after it.
const INDEXER_LAG_MS = 3000;

export function useRegistry() {
  return useQuery({ queryKey: ["registry"], queryFn: api.registry });
}

export function useConnectedWallet(): Connected | null {
  return useSyncExternalStore(connectedWallet.subscribe, connectedWallet.get);
}

/// The local wallets, then the connected browser wallet's account.
export function useWallets() {
  const connected = useConnectedWallet();
  const local = useQuery({ queryKey: ["wallets"], queryFn: api.wallets });
  const data = useMemo(
    () =>
      local.data === undefined
        ? undefined
        : [
            ...local.data,
            ...(connected === null
              ? []
              : [
                  {
                    name: `me (${connected.wallet.name})`,
                    address: connected.account.address,
                    mine: true,
                  },
                ]),
          ],
    [local.data, connected]
  );

  return { ...local, data };
}

/// An organization's labels list by its id, such as `chewing.glass/assets`.
export function useLabelList(id: string | null) {
  return useQuery({
    queryKey: ["labels", id],
    queryFn: () => api.labelList(id ?? ""),
    enabled: id !== null,
  });
}

/// The entries of an organization's list, each with its publisher. `null` until the list loads.
export function useSuggestions(id: string | null): Suggestion[] | null {
  const list = useLabelList(id).data;

  return useMemo(
    () => (id === null || list === undefined ? null : suggestionsOf(id, list.entries)),
    [id, list]
  );
}

/// Every entry of each organization list that an interface of the registry names, with its publisher.
export function useListEntries(): Suggestion[] {
  const ids = useSuggestionLists();
  const lists = useQueries({
    queries: ids.map((id) => ({ queryKey: ["labels", id], queryFn: () => api.labelList(id) })),
  });
  const loaded = lists.map((list) => list.data?.entries.length ?? -1).join(",");

  // biome-ignore lint/correctness/useExhaustiveDependencies: `loaded` changes when a list loads.
  return useMemo(
    () => ids.flatMap((id, at) => suggestionsOf(id, lists[at]?.data?.entries ?? [])),
    [ids.join(","), loaded]
  );
}

const MintAccounts = (value: unknown) =>
  (Reflect.get((value ?? {}) as object, "result") as { value?: unknown[] } | undefined)?.value ??
  [];

/// The decimals and the token program of each mint, from the chain. A mint never changes them.
export function useMintFacts(mints: string[]): Map<string, MintFact> {
  const key = [...new Set(mints)].sort();
  const facts = useQuery({
    queryKey: ["mint-facts", ...key],
    queryFn: async () => {
      const answer = await pageRpc("getMultipleAccounts", [key, { encoding: "jsonParsed" }]);
      return MintAccounts(answer).map(mintFact);
    },
    enabled: key.length > 0,
  });

  return useMemo(() => {
    const read = key.flatMap((mint, at) => {
      const fact = facts.data?.[at];
      return fact === undefined || fact === null ? [] : [[mint, fact] as const];
    });
    return new Map([[NATIVE_MINT, { decimals: NATIVE_DECIMALS, program: NATIVE_MINT }], ...read]);
    // biome-ignore lint/correctness/useExhaustiveDependencies: the key lists the mints.
  }, [key.join(","), facts.data]);
}

export interface MintFact {
  decimals: number;
  program: string;
}

function mintFact(account: unknown): MintFact | null {
  const owner = Reflect.get((account ?? {}) as object, "owner");
  const decimals = (account as { data?: { parsed?: { info?: { decimals?: unknown } } } } | null)
    ?.data?.parsed?.info?.decimals;

  return typeof owner === "string" && typeof decimals === "number"
    ? { decimals, program: owner }
    : null;
}

/// Each organization list that an interface of the registry names in `suggestions`, by id.
export function useSuggestionLists(): string[] {
  const interfaces = useRegistry().data?.interfaces ?? [];

  return useQueries({
    queries: interfaces.flatMap((listed) =>
      listed.shown === null ? [] : [interfaceVersionQuery(listed.id, listed.shown)]
    ),
    combine: suggestionIds,
  });
}

function suggestionIds(results: UseQueryResult<Published<InterfaceDefinition>>[]): string[] {
  const ids = results.flatMap((result) => result.data?.document.suggestions ?? []);

  return [...new Set(ids)].sort();
}

/// One published interface version, with its definition and the registry's bytes.
function interfaceVersionQuery(id: string | null, version: string | null) {
  return queryOptions({
    queryKey: ["interface", id, version],
    queryFn: () => api.interfaceVersion(id ?? "", version ?? ""),
    enabled: id !== null && version !== null,
  });
}

export function useInterfaceVersion(id: string | null, version: string | null) {
  return useQuery(interfaceVersionQuery(id, version));
}

/// The form of one interface version, from the same read as `useInterfaceVersion`.
export function useInterfaceForm(id: string | null, version: string | null) {
  return useQuery({
    ...interfaceVersionQuery(id, version),
    select: (published) => interfaceForm(published.document),
  });
}

/// Each implementation of the interface with its status for `body`, read 250 ms after the inputs
/// stop changing. The last answer stays while the next one loads.
export function useMatches(id: string | null, version: string | null, body: object | null) {
  const settled = useDebounced(body === null ? null : JSON.stringify(body), 250);

  return useQuery({
    queryKey: ["matches", id, version, settled],
    queryFn: () => api.matches(id ?? "", version ?? "", JSON.parse(settled ?? "{}")),
    enabled: id !== null && version !== null && settled !== null,
    placeholderData: keepPreviousData,
    staleTime: 0,
  });
}

export function useImplementationVersion(id: string | null, version: string | null) {
  return useQuery({
    queryKey: ["implementation", id, version],
    queryFn: () => api.implementationVersion(id ?? "", version ?? ""),
    enabled: id !== null && version !== null,
  });
}

export function useCircuitVersion(id: string, version: string | null, enabled: boolean) {
  return useQuery({
    queryKey: ["circuit", id, version],
    queryFn: () => api.circuitVersion(id, version ?? ""),
    enabled: enabled && version !== null,
  });
}

/// Each local wallet's private balances. `noRing` means the wallet started without Privacy Rings.
export function useRing() {
  const ring = useQuery({ queryKey: ["ring"], queryFn: api.ring, staleTime: 0 });
  const noRing = ring.error instanceof ServiceError && ring.error.code === "noRing";

  return { ...ring, noRing };
}

/// Reads the ring again once the indexer has read a transaction that just landed.
export function useRefreshRing() {
  return useRefreshAfterIndexing(["ring"]);
}

function useRefreshAfterIndexing(queryKey: QueryKey) {
  const client = useQueryClient();

  return () => {
    setTimeout(() => client.invalidateQueries({ queryKey }), INDEXER_LAG_MS);
  };
}

export function useShield() {
  const refresh = useRefreshRing();

  return useMutation({
    mutationFn: ({ address, lamports }: { address: string; lamports: number }) =>
      api.shield(address, lamports),
    onSuccess: refresh,
  });
}

export function useAdapterMode() {
  return useMutation({ mutationFn: api.adapterMode });
}

/// `value`, once it has not changed for `delay` milliseconds.
function useDebounced<T>(value: T, delay: number): T {
  const [settled, setSettled] = useState(value);

  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), delay);

    return () => clearTimeout(timer);
  }, [value, delay]);

  return settled;
}
