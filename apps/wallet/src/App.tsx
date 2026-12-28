import { NO_LOOKUPS } from "@intents/command/lookups";
import type { Holding } from "@intents/command/model/holdings";
import { SCOPE_LABEL_KIND } from "@intents/command/model/live";
import { NOTHING_OFFERED } from "@intents/command/model/offered";
import { placeName } from "@intents/command/model/wallet";
import type { Placement } from "@intents/command/parse";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { cancelUnsentTexts } from "@/devnet/cancel";
import { describeUnknown } from "@/devnet/errors";
import { useFollowedMultisigs } from "@/devnet/followed-multisigs";
import type { MultisigReading } from "@/devnet/multisig-reading";
import { savedOrganizations, saveOrganizations } from "@/devnet/organizations";
import { OWNER_KIND_NAMES } from "@/devnet/owner";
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
import { useScope } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { actingAs } from "@/devnet/session";
import { SessionContext } from "@/devnet/session-context";
import { isTemporaryTestKeyWallet } from "@/devnet/test-key";
import type { VectorWallet } from "@/devnet/vector";
import { walletClient } from "@/devnet/wallets";
import { ActivityList } from "./Activity";
import { AppFrame } from "./AppFrame";
import { type Acting, actingOf } from "./acting";
import { BatchPage } from "./Batch";
import { BottomNav } from "./BottomNav";
import { BunkerList, BunkerSwitcher } from "./BunkerSwitcher";
import { Composer } from "./Composer";
import { Connect } from "./Connect";
import { ContactsPage } from "./Contacts";
import { type ComposerState, useComposerState } from "./composer-state";
import { type Activity, type Landed, landedOnDevnet, type WalletState } from "./data";
import { Holdings } from "./Holdings";
import { MultisigPage } from "./Multisig";
import { JoinMultisig } from "./MultisigJoin";
import { useWide } from "./media";
import { withOffers } from "./model/proposal-offer";
import { siblingsOf, walletLabel } from "./model/wallet-label";
import { NameBunkerCallout } from "./NameBunker";
import { BalanceCards, Collectibles, Positions } from "./Overview";
import { RotationPage } from "./Rotation";
import type { RowCommands } from "./RowActions";
import { ScopePage } from "./Scope";
import {
  AppSidebar,
  BunkerNameContext,
  hashOf,
  Page,
  PhoneTopBar,
  type Route,
  routeOf,
} from "./Shell";
import { TransactionFailure } from "./TransactionFailure";
import { listedHoldings } from "./tokens";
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
  /** Resolves once the owner's book is read again. */
  onLanded: (landed: Landed) => Promise<void>;
}

/// The wallet as the pages show it: the vault and its multisigs read from devnet, and the activity
/// that the page keeps.
function useSessionWallet(
  session: Session,
  organizations: readonly string[],
  onCreated: (multisig: string) => void
): SessionWallet {
  const queryClient = useQueryClient();
  const [activity, setActivity] = useState<Activity[]>([]);
  const [before, setBefore] = useState<Holding[] | null>(null);
  const offered = useOffered(organizations, session.wallet.vault);
  const vault = useVault(session.wallet.vault, offered.data);
  const book = useBook(session.wallet.vault);
  const books = useBooks(session.wallets.map((account) => account.vault));
  const validators = useValidators();
  const followed = useFollowedMultisigs(book.data ?? [], session.wallet.vault, offered.data);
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
    offered: offered.data ?? null,
    vault: session.wallet.vault,
    vectorAccount: session.wallet.address,
    owner: session.owner.address,
    ownerKind: session.owner.kind,
    ownerWallet: session.owner.wallet.name,
    ownScope: session.wallet.scope.address,
    ownScopeRules: useScope(session)?.rules.map(({ rule }) => rule),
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
    onLanded,
  };
}

/// The organizations whose definitions the owner chose to see, kept for each owner.
interface ChosenOrganizations {
  organizations: readonly string[];
  choose: (chosen: readonly string[]) => void;
}

function useOrganizations(owner: string): ChosenOrganizations {
  const [organizations, setOrganizations] = useState(() => savedOrganizations(owner));

  return {
    organizations,
    choose: (chosen) => {
      saveOrganizations(owner, chosen);
      setOrganizations(chosen);
    },
  };
}

function ConnectedApp(props: {
  session: Session;
  route: Route;
  onRoute: (route: Route) => void;
  onSession: (session: Session) => void;
  onDisconnect: () => void;
}) {
  const { session, route } = props;
  const chosen = useOrganizations(session.owner.address);
  /// A multisig that the vault creates opens its page, which asks for the label that follows it.
  const state = useSessionWallet(session, chosen.organizations, (address) =>
    props.onRoute({ page: "multisig", address })
  );
  const label = useWalletLabel(session.wallet);
  const wide = useWide();
  const composer = useComposerState(wide);
  const acting = actingOf(route, state.wallet, label.name);
  const walletCommands = walletCommandsOf(state.wallet, acting, composer, props.onRoute);
  const cancelling = useCancel(session, state.onLanded);
  const switchTo = (wallet: VectorWallet) => props.onSession(actingAs(session, wallet));

  return (
    <BunkerNameContext.Provider value={label.name}>
      <AppFrame
        wide={wide}
        sheetOpen={composer.sheetOpen}
        navigation={
          wide ? (
            <AppSidebar
              route={route}
              wallet={state.wallet}
              commands={walletCommands.commands}
              switcher={<BunkerSwitcher onSwitch={switchTo} />}
              onCancelTexts={cancelling.start}
              onDisconnect={props.onDisconnect}
            />
          ) : (
            <PhoneTopBar />
          )
        }
        bottomNav={
          <BottomNav
            route={route}
            onAct={composer.reveal}
            more={{
              wallet: state.wallet,
              switcher: <BunkerList onSwitch={switchTo} />,
              onCancelTexts: cancelling.start,
              onDisconnect: props.onDisconnect,
            }}
          />
        }
        composer={
          <Composer
            wide={wide}
            acting={acting}
            wallet={state.wallet}
            onLanded={state.onLanded}
            state={composer}
          />
        }
      >
        <Notices
          vaultError={state.vaultError}
          cancel={cancelling.notice}
          cancelError={cancelling.error}
        />
        {isTemporaryTestKeyWallet(session.owner.wallet.name) && (
          <p className="type-body-xs text-subtle">
            Browser storage is unavailable. This test key is temporary and will disappear when the
            page closes.
          </p>
        )}
        <RoutePage
          session={session}
          route={route}
          state={state}
          walletCommands={walletCommands}
          chosen={chosen}
          onRoute={props.onRoute}
          onSession={props.onSession}
          onMultisigStart={composer.start}
          bunkerName={label.name}
        />
        <p className="mt-auto type-body-xs text-subtle">
          A devnet demo. Its programs are unaudited, so use it only with test tokens.
        </p>
      </AppFrame>
    </BunkerNameContext.Provider>
  );
}

/// The page that the route names.
function RoutePage(props: {
  session: Session;
  route: Route;
  state: SessionWallet;
  walletCommands: WalletCommands;
  chosen: ChosenOrganizations;
  onRoute: (route: Route) => void;
  onSession: (session: Session) => void;
  /** Starts a command of the multisig whose page shows. */
  onMultisigStart: (placement: Placement) => void;
  bunkerName: string;
}) {
  const { route, state, walletCommands, chosen } = props;
  const shared = { wallet: state.wallet, onLanded: state.onLanded };
  const listed = [...(state.wallet.offered?.organizations ?? []), ...chosen.organizations];

  switch (route.page) {
    case "wallet":
      return (
        <WalletPage
          {...shared}
          activity={state.activity}
          before={state.before}
          unnamedAs={state.unnamedAs}
          name={props.bunkerName}
          onStart={walletCommands.commands.onStart}
        />
      );
    case "contacts":
      return <ContactsPage {...shared} commands={walletCommands.commands} />;
    case "scope":
      return (
        <ScopePage
          sources={{
            listed: [...new Set(listed)],
            enabled: chosen.organizations,
            onEnabled: chosen.choose,
          }}
          onLanded={state.onLanded}
          onOpened={props.onSession}
        />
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
          onStart={props.onMultisigStart}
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
  onStart: (placement: Placement) => void;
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
}) {
  return (
    <>
      {props.vaultError !== null && (
        <p className="type-body-xs text-danger">Devnet did not answer: {props.vaultError}</p>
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

/// The bunker's own commands, which a row of any page starts in the composer. On a multisig's page
/// the composer acts as the multisig, so a bunker's command opens the bunker's overview first.
interface WalletCommands {
  commands: RowCommands;
}

function walletCommandsOf(
  wallet: WalletState,
  acting: Acting,
  composer: ComposerState,
  onRoute: (route: Route) => void
): WalletCommands {
  const commands: RowCommands = {
    context: walletContext(wallet),
    onStart: (placement) => {
      if (acting.scope.kind !== "wallet") onRoute({ page: "wallet" });
      composer.start(placement);
    },
  };

  return { commands };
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
  /** The bunker's name, which heads its overview. */
  name: string;
  onStart: (placement: Placement) => void;
}) {
  const history = useHistory(props.wallet.vault);
  const recent = recentInterfaces(history.data?.pages.flatMap((page) => page.transactions) ?? []);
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
          <Badge>{OWNER_KIND_NAMES[props.wallet.ownerKind]} owner</Badge>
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
      <BalanceCards wallet={props.wallet} />
      <div className="grid grid-cols-1 gap-xl pt-(--gap-lg) xl:grid-cols-2">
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
          emptyText="What you do in this session shows here."
        />
      </div>
    </Page>
  );
}
