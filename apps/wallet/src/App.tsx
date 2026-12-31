import { NO_LOOKUPS } from "@intents/command/lookups";
import type { Holding } from "@intents/command/model/holdings";
import { SCOPE_LABEL_KIND } from "@intents/command/model/live";
import { NOTHING_OFFERED, type Offered } from "@intents/command/model/offered";
import { placeName } from "@intents/command/model/wallet";
import type { Placement } from "@intents/command/parse";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { Address } from "@solana/ui/address";
import {
  type QueryFilters,
  useIsFetching,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { cancelUnsentTexts } from "@/devnet/cancel";
import { useCatalog } from "@/devnet/catalog";
import { describeUnknown } from "@/devnet/errors";
import { useFollowedMultisigs } from "@/devnet/followed-multisigs";
import { type GoverningScope, governingView, useGoverningScope } from "@/devnet/governing-scope";
import type { MultisigReading } from "@/devnet/multisig-reading";
import { rankedPublishers, usePicks } from "@/devnet/publisher-picks";
import {
  bookKey,
  HISTORIES_KEY,
  MULTISIGS_KEY,
  multisigKey,
  useBook,
  useBooks,
  useHistory,
  useOffered,
  useValidators,
  useVault,
  vaultKey,
} from "@/devnet/queries";
import { recentInterfaces } from "@/devnet/recent-interfaces";
import type { Session } from "@/devnet/session";
import { actingAs } from "@/devnet/session";
import { SessionContext } from "@/devnet/session-context";
import { isTemporaryTestKeyWallet } from "@/devnet/test-key";
import type { VectorWallet } from "@/devnet/vector";
import { useSlotTime } from "@/devnet/version-age";
import { walletClient } from "@/devnet/wallets";
import { registryValues } from "@/model/registry-values";
import { organizationOf, scopeRulesOf } from "@/model/scope-rule";
import { ActivityList } from "./Activity";
import { BatchPage } from "./Batch";
import { BunkerSwitcher } from "./BunkerSwitcher";
import { Connect } from "./Connect";
import { DevnetError } from "./DevnetError";
import { type Activity, type Landed, landedOnDevnet, type WalletState } from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { LabelsPage } from "./Labels";
import { MultisigPage } from "./Multisig";
import { JoinMultisig } from "./MultisigJoin";
import { withOffers } from "./model/proposal-offer";
import { siblingsOf, unnamedScope, walletLabel } from "./model/wallet-label";
import { NameBunkerCallout, NameScopeCallout } from "./NameBunker";
import { BalanceCards, Collectibles, Positions } from "./Overview";
import { RotationPage } from "./Rotation";
import type { RowCommands } from "./RowActions";
import { ScopePage } from "./Scope";
import { AppSidebar, BunkerNameContext, hashOf, Page, type Route, routeOf } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";
import { listedHoldings } from "./tokens";
import { WaitingActions } from "./WaitingActions";
import { WaitingLandedCard, type WaitingLanding } from "./WaitingLandedCard";
import { WalletsPage } from "./Wallets";
import { useWalletLabel } from "./WalletTitle";

/// The page opens on connect, as a first visit does. A page's hash opens a connected wallet there.
function useRoute(): [Route | null, (route: Route | null) => void] {
  const [route, setRoute] = useState<Route | null>(() => routeOf(location.hash));

  useEffect(() => {
    const onHash = () => setRoute(routeOf(location.hash));
    addEventListener("hashchange", onHash);
    return () => removeEventListener("hashchange", onHash);
  }, []);

  return [
    route,
    (next) => {
      location.hash = next === null ? "" : hashOf(next);
      setRoute(next);
    },
  ];
}

export function App() {
  const [route, setRoute] = useRoute();
  const [session, setSession] = useState<Session | null>(null);

  if (route === null || session === null) {
    return (
      <Connect
        onDone={(connected) => {
          setSession(connected);
          setRoute(route ?? { page: "wallet" });
        }}
      />
    );
  }

  return (
    <SessionContext.Provider value={session}>
      <ConnectedApp
        session={session}
        route={route}
        onRoute={setRoute}
        onSession={setSession}
        onDisconnect={() => {
          void walletClient.wallet.disconnect();
          setSession(null);
          setRoute(null);
        }}
      />
    </SessionContext.Provider>
  );
}

const NO_POSITION_TOKENS: ReadonlySet<string> = new Set();

interface SessionWallet {
  wallet: WalletState;
  activity: Activity[];
  /** The vault's holdings before the last landing, so the holdings show what it changed. */
  before: Holding[] | null;
  vaultError: string | null;
  /** The followed multisigs that devnet has not answered for yet. */
  readingMultisigs: string[];
  /** The index name of the vault, when the owner's book, once read, has no label for it. */
  unnamedAs: string | null;
  /** The label that the open text gives the own scope, when the book, once read, has none. */
  unnamedScope: string | null;
  /** Resolves once the owner's book is read again. */
  onLanded: (landed: Landed) => Promise<void>;
}

/// The wallet as the pages show it: the vault and its multisigs read from devnet, and the activity
/// that the page keeps.
function useSessionWallet(session: Session, onCreated: (multisig: string) => void): SessionWallet {
  const queryClient = useQueryClient();
  const [activity, setActivity] = useState<Activity[]>([]);
  const [before, setBefore] = useState<Holding[] | null>(null);
  const governing = useGoverningScope(session);
  const offered = useOfferedUnder(governing, session.wallet.vault);
  const vault = useVault(session.wallet.vault, offered ?? undefined);
  const book = useBook(session.wallet.vault);
  const books = useBooks(session.wallets.map((account) => account.vault));
  const validators = useValidators();
  const slotTime = useSlotTime();
  const followed = useFollowedMultisigs(
    book.data ?? [],
    session.wallet.vault,
    offered ?? undefined
  );
  const reading = vault.data;

  const read: WalletState = {
    multisigs: followed.multisigs,
    holdings: reading?.holdings ?? [],
    earn: reading?.earn ?? [],
    liquid: reading?.liquid ?? [],
    positions: reading?.positions ?? [],
    positionTokens: reading?.positionTokens ?? NO_POSITION_TOKENS,
    stakes: reading?.stakes ?? [],
    validators: validators.data ?? [],
    collectibles: reading?.collectibles ?? [],
    book: book.data ?? [],
    offered,
    vault: session.wallet.vault,
    vectorAccount: session.wallet.address,
    owner: session.owner.address,
    ownerKind: session.owner.kind,
    ownerWallet: session.owner.wallet.name,
    ownScope: session.wallet.scope.address,
    ...(slotTime === undefined ? {} : { secondsPerSlot: slotTime.secondsPerSlot }),
    ownScopeRules: ownRules(governing),
    scopeDenies: governingDenies(governing),
    siblings: siblingsOf(session.wallets, books, session.wallet.vault),
    self: { name: walletLabel(session.wallet, book.data).name, address: session.wallet.vault },
  };
  const wallet: WalletState = { ...read, multisigs: withOffers(read.multisigs, read) };

  const onLanded = (landed: Landed) => {
    setActivity((current) => [landed.activity, ...current]);
    setBefore(wallet.holdings);

    const created = landed.kept.find((output) => output.kind === SCOPE_LABEL_KIND);
    if (created !== undefined) onCreated(created.value);

    void queryClient.invalidateQueries({ queryKey: vaultKey(session.wallet.vault) });
    // An action on a multisig's page lands in its Squads vault's history too.
    void queryClient.invalidateQueries({ queryKey: HISTORIES_KEY });
    void queryClient.invalidateQueries({ queryKey: MULTISIGS_KEY });
    void queryClient.invalidateQueries({ queryKey: ["lamports"] });
    return queryClient.invalidateQueries({ queryKey: bookKey(session.wallet.vault) });
  };

  const failure = vault.error ?? validators.error ?? followed.error ?? null;
  const vaultError = failure === null ? null : describeUnknown(failure);

  const own = walletLabel(session.wallet, book.data);
  const unnamedAs = own.kind === "fallback" ? own.name : null;

  return {
    wallet,
    activity,
    before,
    vaultError,
    readingMultisigs: followed.reading,
    unnamedAs,
    unnamedScope: unnamedScope(session.wallet, book.data),
    onLanded,
  };
}

/// What the governing scope lets the vault run, ranked by the publishers that the person picked
/// when two of them offered the same words. A scope that fails to read offers nothing. The catalog
/// names the publishers, actions and providers that the scope actions take, once it loads.
function useOfferedUnder(governing: GoverningScope, vault: string): Offered | null {
  const view = governingView(governing);
  const rules =
    governing.kind === "failed"
      ? { allows: [], denies: [] }
      : view === undefined
        ? undefined
        : scopeRulesOf(view);
  const offered = useOffered(rules, vault).data;
  const picks = usePicks(vault);
  const catalog = useCatalog().data;

  return useMemo(() => {
    if (offered === undefined) return null;

    const publishers = [...offered.implementations.values()]
      .flat()
      .map((implementation) => organizationOf(implementation.id));
    const chosen = rankedPublishers(picks, [...new Set(publishers)]);

    return catalog === undefined
      ? { ...offered, chosen }
      : { ...offered, chosen, named: registryValues(catalog) };
  }, [offered, picks, catalog]);
}

const governingDenies = (governing: GoverningScope): readonly string[] => {
  const view = governingView(governing);

  return view === undefined ? [] : scopeRulesOf(view).denies;
};

const ownRules = (governing: GoverningScope): readonly string[] | undefined =>
  governing.kind === "own" || governing.kind === "followed"
    ? governing.own.rules.map(({ rule }) => rule)
    : undefined;

function ConnectedApp(props: {
  session: Session;
  route: Route;
  onRoute: (route: Route) => void;
  onSession: (session: Session) => void;
  onDisconnect: () => void;
}) {
  const { session, route } = props;
  /// A multisig that the vault creates opens its page, which asks for the label that follows it.
  const state = useSessionWallet(session, (address) =>
    props.onRoute({ page: "multisig", address })
  );
  const walletCommands = useWalletCommands(state.wallet, route, props.onRoute);
  const label = useWalletLabel(session.wallet);
  const cancelling = useCancel(session, state.onLanded);
  const switchTo = (wallet: VectorWallet) => props.onSession(actingAs(session, wallet));

  return (
    <BunkerNameContext.Provider value={label.name}>
      <div className="flex min-h-dvh max-md:flex-col">
        <AppSidebar
          route={route}
          wallet={state.wallet}
          commands={walletCommands.commands}
          switcher={<BunkerSwitcher onSwitch={switchTo} />}
          onCancelTexts={cancelling.start}
          onDisconnect={props.onDisconnect}
        />
        <main className="flex min-w-0 flex-1 flex-col gap-xl pt-[calc(2*var(--padding-xs))] pb-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:pt-xs max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]">
          <Notices
            vaultError={state.vaultError}
            cancel={cancelling.notice}
            cancelError={cancelling.error}
            temporaryKey={isTemporaryTestKeyWallet(session.owner.wallet.name)}
          />
          <RoutePage
            session={session}
            route={route}
            state={state}
            walletCommands={walletCommands}
            onRoute={props.onRoute}
            onSession={props.onSession}
            bunkerName={label.name}
          />
        </main>
      </div>
    </BunkerNameContext.Provider>
  );
}

/// The page that the route names.
function RoutePage(props: {
  session: Session;
  route: Route;
  state: SessionWallet;
  walletCommands: WalletCommands;
  onRoute: (route: Route) => void;
  onSession: (session: Session) => void;
  bunkerName: string;
}) {
  const { route, state, walletCommands } = props;
  const shared = { wallet: state.wallet, onLanded: state.onLanded };

  switch (route.page) {
    case "wallet":
      return (
        <WalletPage
          {...shared}
          activity={state.activity}
          before={state.before}
          unnamedAs={state.unnamedAs}
          unnamedScope={state.unnamedScope}
          name={props.bunkerName}
          started={walletCommands.started}
          onStart={walletCommands.commands.onStart}
        />
      );
    case "labels":
      return <LabelsPage {...shared} commands={walletCommands.commands} />;
    case "scope":
      return (
        <ScopePage wallet={state.wallet} onLanded={state.onLanded} onOpened={props.onSession} />
      );
    case "wallets":
      return (
        <WalletsPage
          wallet={state.wallet}
          commands={walletCommands.commands}
          onSwitch={(wallet: VectorWallet) => props.onSession(actingAs(props.session, wallet))}
          onOpened={props.onSession}
        />
      );
    case "rotation":
      return (
        <RotationPage
          onLanded={state.onLanded}
          onRotated={(session) => {
            props.onSession(session);
            props.onRoute({ page: "wallet" });
          }}
        />
      );
    case "join":
    case "multisig":
    case "batch":
      return (
        <MultisigRoute
          {...shared}
          route={route}
          onRoute={props.onRoute}
          reading={state.readingMultisigs}
          commands={walletCommands.commands}
        />
      );
  }
}

/// A page of a followed multisig, or the page that adds a multisig that the owner's book does not follow.
function MultisigRoute(props: {
  wallet: WalletState;
  onLanded: (landed: Landed) => Promise<void>;
  route: Extract<Route, { page: "join" | "multisig" | "batch" }>;
  onRoute: (route: Route) => void;
  /** The followed multisigs that devnet has not answered for yet. */
  reading: string[];
  commands: RowCommands;
}) {
  const { route, wallet } = props;
  const queryClient = useQueryClient();
  const address = route.page === "join" ? undefined : route.address;
  const multisig = wallet.multisigs.find((followed) => followed.address === address);

  const onAdd = async (read: MultisigReading, landed: Landed) => {
    queryClient.setQueryData(multisigKey(read.address, wallet.vault), read);
    await props.onLanded(landed);
    props.onRoute({ page: "multisig", address: read.address });
  };

  if (multisig !== undefined && route.page === "batch")
    return (
      <BatchPage
        key={hashOf(route)}
        wallet={wallet}
        onLanded={props.onLanded}
        multisig={multisig}
        index={route.index}
      />
    );

  if (multisig !== undefined)
    return <MultisigPage key={multisig.address} {...props} multisig={multisig} />;

  if (address !== undefined && props.reading.includes(address))
    return (
      <Page title={placeName(address, wallet)} description="Reading it from devnet…">
        {null}
      </Page>
    );

  return (
    <JoinMultisig
      key={hashOf(route)}
      wallet={wallet}
      commands={props.commands}
      address={address}
      onAdd={onAdd}
    />
  );
}

function Notices(props: {
  vaultError: string | null;
  cancel: string | null;
  cancelError: unknown;
  temporaryKey: boolean;
}) {
  const failed = useFailedReads();

  return (
    <>
      {props.temporaryKey && (
        <p className="type-body-xs text-subtle">
          Browser storage is unavailable. This test key is temporary and will disappear when the
          page closes.
        </p>
      )}
      {props.vaultError !== null && (
        <DevnetError reason={props.vaultError} retrying={failed.retrying} onRetry={failed.retry} />
      )}
      {props.cancel !== null && <p className="type-body-xs text-subtle">{props.cancel}</p>}
      {props.cancelError !== null && (
        <TransactionFailure
          error={props.cancelError}
          lead="Cancellation could not be confirmed: "
        />
      )}
    </>
  );
}

const FAILED_READS: QueryFilters = {
  type: "active",
  predicate: (query) => query.state.status === "error",
};

/// The reads of the shown page that failed, and the control that reads them again.
function useFailedReads() {
  const queryClient = useQueryClient();

  return {
    retrying: useIsFetching(FAILED_READS) > 0,
    retry: () => void queryClient.refetchQueries(FAILED_READS),
  };
}

/// The owner's cancel of every unsent text. It moves every lane, so each open preview plans again.
function useCancel(session: Session, onLanded: (landed: Landed) => Promise<void>) {
  const queryClient = useQueryClient();
  const cancelling = useMutation({
    mutationFn: () => cancelUnsentTexts(session),
    onSuccess: (signature) => {
      void onLanded(landedOnDevnet("Cancelled every unsent text", signature));
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
    },
  });

  return {
    notice: cancelling.isPending ? "Cancelling every unsent text…" : null,
    error: cancelling.error,
    start: () => {
      if (!cancelling.isPending) cancelling.mutate();
    },
  };
}

/// The bunker's own commands, which a row of any page starts in the overview's box. A started
/// command belongs to one visit of the overview.
interface WalletCommands {
  started: Placement | null;
  commands: RowCommands;
}

function useWalletCommands(
  wallet: WalletState,
  route: Route,
  onRoute: (route: Route) => void
): WalletCommands {
  const [started, setStarted] = useState<Placement | null>(null);
  if (route.page !== "wallet" && started !== null) setStarted(null);

  const commands: RowCommands = {
    context: walletContext(wallet),
    onStart: (placement) => {
      setStarted(placement);
      onRoute({ page: "wallet" });
    },
  };

  return { started, commands };
}

/// The command context of the vault's own page.
function walletContext(
  wallet: WalletState,
  recent: readonly string[] = []
): RowCommands["context"] {
  return {
    wallet,
    offered: wallet.offered ?? NOTHING_OFFERED,
    scope: { kind: "wallet" },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent,
  };
}

function WalletPage(props: {
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  activity: Activity[];
  before: Holding[] | null;
  unnamedAs: string | null;
  unnamedScope: string | null;
  /** The bunker's name, which heads its overview. */
  name: string;
  /** A command that a row starts in the box, here or on another page. */
  started: Placement | null;
  onStart: (placement: Placement) => void;
}) {
  const history = useHistory(props.wallet.vault);
  const recent = recentInterfaces(history.data?.pages.flatMap((page) => page.transactions) ?? []);
  const [waitingLanding, setWaitingLanding] = useState<WaitingLanding | null>(null);
  const waitingLatest =
    waitingLanding !== null && waitingLanding.signature === props.activity[0]?.signature;
  const commands: RowCommands = {
    context: walletContext(props.wallet, recent),
    onStart: props.onStart,
  };

  return (
    <Page
      title={props.name}
      description={
        <span className="flex flex-wrap items-center gap-xs">
          <Address value={props.wallet.vault} className="text-strong" />
        </span>
      }
    >
      {props.unnamedAs !== null && (
        <NameBunkerCallout
          vault={props.wallet.vault}
          fallbackName={props.unnamedAs}
          commands={commands}
        />
      )}
      {props.unnamedScope !== null && props.wallet.ownScope !== undefined && (
        <NameScopeCallout
          scope={props.wallet.ownScope}
          name={props.unnamedScope}
          commands={commands}
        />
      )}
      <BalanceCards wallet={props.wallet} />
      <IntentPanel {...props} scope={{ kind: "wallet" }} landedElsewhere={waitingLatest} />
      {waitingLanding !== null && waitingLatest && (
        <WaitingLandedCard landing={waitingLanding} wallet={props.wallet} />
      )}
      <WaitingActions
        wallet={props.wallet}
        onLanded={(landed, waiting) => {
          setWaitingLanding(waiting);
          props.onLanded(landed);
        }}
      />
      <div className="grid grid-cols-1 gap-xl pt-(--gap-lg) lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-xl">
          <Holdings
            holdings={listedHoldings(props.wallet.holdings, props.wallet.positionTokens)}
            before={
              props.before === null
                ? null
                : listedHoldings(props.before, props.wallet.positionTokens)
            }
            commands={commands}
          />
          <Positions wallet={props.wallet} commands={commands} />
          <Collectibles wallet={props.wallet} commands={commands} />
        </div>
        <ActivityList
          vault={props.wallet.vault}
          activity={props.activity}
          wallet={props.wallet}
          emptyText="No activity yet."
        />
      </div>
    </Page>
  );
}
