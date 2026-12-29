// What the playground reads from the service and the local wallet, as react-query queries. Each
// query's key names what it reads, so a component asks for data and never fetches it by hand.

import { type Connected, connectedWallet } from "@intents/client/browser-wallet";
import type { DocumentKind } from "@intents/client/registry-links";
import {
  type InterfaceDefinition,
  interfaceForm,
  type Published,
  ServiceError,
} from "@intents/client/service";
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
import { api, type Wallet } from "@/api";
import { type Bunker, bunkerMode, bunkerOf } from "@/bunker";
import { type LabelRun, labelRuns } from "@/label-runs";
import { type Suggestion, suggestionsOf } from "@/labels";
import { NATIVE_DECIMALS, NATIVE_MINT } from "@/names";
import { LOCAL_STACK, pageRpc } from "@/rpc";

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

/// Whether Bunker mode is on.
export function useBunkerMode(): boolean {
  return useSyncExternalStore(bunkerMode.subscribe, bunkerMode.get);
}

/// The connected wallet's Vector wallet, while Bunker mode is on.
export function useBunker() {
  const connected = useConnectedWallet();
  const owner = connected?.account.address ?? null;
  const enabled = useBunkerMode() && connected !== null;

  return useQuery({
    queryKey: ["bunker", owner],
    queryFn: () =>
      connected === null
        ? Promise.reject(new Error("No wallet is connected."))
        : bunkerOf(connected),
    enabled,
    select: (bunker): Bunker | null => (enabled ? bunker : null),
  });
}

/// The local wallets, then the browser wallet: its Vector wallet's system wallet in Bunker mode, or
/// its own account.
export function useWallets() {
  const connected = useConnectedWallet();
  const bunker = useBunker().data ?? null;
  const mode = useBunkerMode();
  const local = useQuery({ queryKey: ["wallets"], queryFn: api.wallets, enabled: LOCAL_STACK });
  const localWallets = LOCAL_STACK ? local.data : [];
  const data = useMemo(
    () =>
      localWallets === undefined
        ? undefined
        : [...localWallets, ...browserWallets(connected, mode, bunker)],
    [localWallets, connected, bunker, mode]
  );

  return { ...local, data };
}

function browserWallets(
  connected: Connected | null,
  mode: boolean,
  bunker: Bunker | null
): Wallet[] {
  if (connected === null) return [];

  if (!mode) {
    return [
      { name: `me (${connected.wallet.name})`, address: connected.account.address, mine: true },
    ];
  }

  return bunker === null
    ? []
    : [{ name: `me (${connected.wallet.name} bunker)`, address: bunker.systemWallet, mine: true }];
}

/// The labels that the page adds to the Vector wallet's book, while a run is open.
export function useLabelRun(): LabelRun | null {
  return useSyncExternalStore(labelRuns.subscribe, labelRuns.get);
}

/// The book of the Vector wallet's system wallet, while Bunker mode is on.
export function useBook() {
  const systemWallet = useBunker().data?.systemWallet ?? null;

  return useQuery({
    queryKey: ["book", systemWallet],
    queryFn: () => api.book(systemWallet ?? ""),
    enabled: systemWallet !== null,
  });
}

/// Reads the book again, after a `labels.add` lands.
export function useRefreshBook() {
  const client = useQueryClient();

  return () => {
    client.invalidateQueries({ queryKey: ["book"] }).catch(() => undefined);
  };
}

/// An organization's labels list by its id, such as `solana.org/assets`.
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

const MintAccounts = (result: unknown) => (result as { value?: unknown[] } | null)?.value ?? [];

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

/// One version of an interface or an implementation, under the key of the tab that shows it.
export function usePublishedVersion(kind: DocumentKind, id: string, version: string) {
  return useQuery<Published<unknown>>({
    queryKey: [kind, id, version],
    queryFn: () =>
      kind === "interface"
        ? api.interfaceVersion(id, version)
        : api.implementationVersion(id, version),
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
  const ring = useQuery({
    queryKey: ["ring"],
    queryFn: api.ring,
    staleTime: 0,
    enabled: LOCAL_STACK,
  });
  const noRing =
    !LOCAL_STACK || (ring.error instanceof ServiceError && ring.error.code === "noRing");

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
