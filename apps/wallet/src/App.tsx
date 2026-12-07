import type { Holding } from "@sdp/intents-command/model/holdings";
import { SCOPE_LABEL_KIND } from "@sdp/intents-command/model/live";
import { NOTHING_OFFERED } from "@sdp/intents-command/model/offered";
import { placeName } from "@sdp/intents-command/model/wallet";
import type { Placement } from "@sdp/intents-command/parse";
import { recentInterfaces } from "@sdp/intents-command/rank";
import { Address } from "@solana/ui/address";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { submitCancelUnsentTexts } from "@/devnet/cancel";
import { describeUnknown } from "@/devnet/errors";
import { useFollowedMultisigs } from "@/devnet/followed-multisigs";
import type { MultisigReading } from "@/devnet/multisig-reading";
import { savedOrganizations, saveOrganizations } from "@/devnet/organizations";
import {
  bookKey,
  historyKey,
  MULTISIGS_KEY,
  multisigKey,
  useBook,
  useHistory,
  useOffered,
  useValidators,
  useVault,
  vaultKey,
} from "@/devnet/queries";
import { confirmRevocation } from "@/devnet/revocation";
import { useBunkerScope } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { SessionContext } from "@/devnet/session-context";
import { isTemporaryTestKeyWallet } from "@/devnet/test-key";
import { vaultRow } from "@/devnet/vault-label";
import { walletClient } from "@/devnet/wallets";
import { ActivityList } from "./Activity";
import { Connect } from "./Connect";
import { ContactsPage } from "./Contacts";
import { type Activity, type Landed, landedOnDevnet, type WalletState } from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { MultisigPage } from "./Multisig";
import { JoinMultisig } from "./MultisigJoin";
import { BalanceCards, Collectibles, Positions } from "./Overview";
import { NamePrompt, type RowCommands } from "./RowActions";
import { ScopePage } from "./Scope";
import { AppSidebar, hashOf, Page, type Route, routeOf } from "./Shell";
import { useVaultNaming, VaultNaming } from "./VaultLabel";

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
        onDisconnect={() => {
          void walletClient.wallet.disconnect();
          setSession(null);
          setRoute(null);
        }}
      />
    </SessionContext.Provider>
  );
}

interface SessionWallet {
  wallet: WalletState;
  activity: Activity[];
  /** The vault's holdings before the last landing, so the holdings show what it changed. */
  before: Holding[] | null;
  vaultError: string | null;
  /** The followed multisigs that devnet has not answered for yet. */
  readingMultisigs: string[];
  /** Whether the owner's book, once read, has no label for the vault. */
  vaultUnlabeled: boolean;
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
  const offered = useOffered(organizations);
  const vault = useVault(session.bunker.vault, offered.data);
  const book = useBook(session.bunker.vault);
  const validators = useValidators();
  const followed = useFollowedMultisigs(book.data ?? [], offered.data);
  const reading = vault.data;

  const wallet: WalletState = {
    multisigs: followed.multisigs,
    holdings: reading?.holdings ?? [],
    earn: reading?.earn ?? [],
    liquid: reading?.liquid ?? [],
    positions: reading?.positions ?? [],
    stakes: reading?.stakes ?? [],
    validators: validators.data ?? [],
    collectibles: reading?.collectibles ?? [],
    book: book.data ?? [],
    offered: offered.data ?? null,
    vault: session.bunker.vault,
    owner: session.owner.account.address,
    ownerWallet: session.owner.wallet.name,
  };

  const onLanded = (landed: Landed) => {
    setActivity((current) => [landed.activity, ...current]);
    setBefore(wallet.holdings);

    const created = landed.kept.find((output) => output.kind === SCOPE_LABEL_KIND);
    if (created !== undefined) onCreated(created.value);

    void queryClient.invalidateQueries({ queryKey: vaultKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: historyKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: MULTISIGS_KEY });
    return queryClient.invalidateQueries({ queryKey: bookKey(session.bunker.vault) });
  };

  const failure = vault.error ?? validators.error ?? followed.error ?? null;
  const vaultError = failure === null ? null : describeUnknown(failure);

  const vaultUnlabeled =
    book.data !== undefined && !book.data.some((entry) => entry.address === session.bunker.vault);

  return {
    wallet,
    activity,
    before,
    vaultError,
    readingMultisigs: followed.reading,
    vaultUnlabeled,
    onLanded,
  };
}

function ConnectedApp(props: {
  session: Session;
  route: Route;
  onRoute: (route: Route) => void;
  onDisconnect: () => void;
}) {
  const { session, route } = props;
  const [developer, setDeveloper] = useState(false);
  const [organizations, setOrganizations] = useState(savedOrganizations);
  /// A multisig that the vault creates opens its page, which asks for the label that follows it.
  const { wallet, activity, before, vaultError, readingMultisigs, onLanded, ...rest } =
    useSessionWallet(session, organizations, (address) =>
      props.onRoute({ page: "multisig", address })
    );
  const walletCommands = useWalletCommands(wallet, route, props.onRoute);
  const { naming, settle } = useVaultNaming(session);
  const chooseOrganizations = (chosen: readonly string[]) => {
    saveOrganizations(chosen);
    setOrganizations(chosen);
  };
  const shared = { developer, wallet, onLanded };
  const cancelling = useCancel(session, onLanded);
  const scope = useBunkerScope(session.owner.account.address);

  return (
    <div className="flex min-h-dvh max-md:flex-col">
      <AppSidebar
        route={route}
        wallet={wallet}
        commands={walletCommands.commands}
        scopeMode={scope?.mode ?? null}
        developer={developer}
        onDeveloper={setDeveloper}
        organizations={organizations}
        onOrganizations={chooseOrganizations}
        onCancelTexts={cancelling.start}
        onDisconnect={props.onDisconnect}
      />
      <main className="flex min-w-0 flex-1 flex-col gap-xl pt-[calc(2*var(--padding-xs))] pb-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:pt-xs max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]">
        {naming.kind === "waiting" && rest.vaultUnlabeled && wallet.offered !== null && (
          <VaultNaming context={walletContext(wallet)} onLanded={onLanded} onSettled={settle} />
        )}
        <Notices
          vaultError={vaultError}
          naming={naming.kind === "failed" ? naming.failure : null}
          cancel={cancelling.notice}
        />
        {isTemporaryTestKeyWallet(session.owner.wallet.name) && (
          <p className="type-body-xs text-subtle">
            Browser storage is unavailable. This test key is temporary and will disappear when the
            page closes.
          </p>
        )}
        {route.page === "wallet" && (
          <WalletPage
            {...shared}
            activity={activity}
            before={before}
            vaultUnlabeled={rest.vaultUnlabeled}
            started={walletCommands.started}
            onStart={walletCommands.commands.onStart}
          />
        )}
        {route.page === "contacts" && <ContactsPage {...shared} />}
        {route.page === "scope" && <ScopePage onLanded={onLanded} />}
        {(route.page === "join" || route.page === "multisig") && (
          <MultisigRoute
            {...shared}
            route={route}
            onRoute={props.onRoute}
            reading={readingMultisigs}
            commands={walletCommands.commands}
          />
        )}
        <p className="mt-auto type-body-xs text-subtle">
          A devnet demo. Its programs are unaudited, so use it only with test tokens.
        </p>
      </main>
    </div>
  );
}

/// A followed multisig's page, or the page that adds a multisig that the owner's book does not follow.
function MultisigRoute(props: {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => Promise<void>;
  route: Extract<Route, { page: "join" | "multisig" }>;
  onRoute: (route: Route) => void;
  /** The followed multisigs that devnet has not answered for yet. */
  reading: string[];
  commands: RowCommands;
}) {
  const { route, wallet } = props;
  const queryClient = useQueryClient();
  const address = route.page === "multisig" ? route.address : undefined;
  const multisig = wallet.multisigs.find((followed) => followed.address === address);

  const onAdd = async (read: MultisigReading, landed: Landed) => {
    queryClient.setQueryData(multisigKey(read.address), read);
    await props.onLanded(landed);
    props.onRoute({ page: "multisig", address: read.address });
  };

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
  naming: string | null;
  cancel: string | null;
}) {
  return (
    <>
      {props.vaultError !== null && (
        <p className="type-body-xs text-danger">Devnet did not answer: {props.vaultError}</p>
      )}
      {props.naming !== null && (
        <p className="type-body-xs text-danger">The vault has no label yet: {props.naming}</p>
      )}
      {props.cancel !== null && <p className="type-body-xs text-subtle">{props.cancel}</p>}
    </>
  );
}

/// The owner's cancel of every unsent text. It moves every lane, so each open preview plans again.
function useCancel(session: Session, onLanded: (landed: Landed) => void) {
  const queryClient = useQueryClient();

  const confirming = useMutation({
    mutationFn: confirmRevocation,
    onSuccess: (signature) => {
      onLanded(landedOnDevnet("Cancelled every unsent text", signature));
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
    },
  });
  const submitting = useMutation({
    mutationFn: () => submitCancelUnsentTexts(session),
    onSuccess: (receipt) => confirming.mutate(receipt),
  });
  const error = submitting.error ?? confirming.error;
  const notice = submitting.isPending
    ? "Submitting the cancellation…"
    : confirming.isPending
      ? "Cancellation submitted. Waiting for devnet confirmation…"
      : error === null
        ? null
        : `Cancellation could not be confirmed: ${describeUnknown(error)}`;

  return {
    notice,
    start: () => {
      if (submitting.isPending || confirming.isPending) return;

      confirming.reset();
      submitting.mutate();
    },
  };
}

/// The vault's own commands, which a row of any page starts in the wallet page's box. A started
/// command belongs to one visit of the wallet page.
function useWalletCommands(wallet: WalletState, route: Route, onRoute: (route: Route) => void) {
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
    recent,
  };
}

function WalletPage(props: {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  activity: Activity[];
  before: Holding[] | null;
  vaultUnlabeled: boolean;
  /** A command that a row starts in the box, here or on a multisig's page. */
  started: Placement | null;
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
      title="Wallet"
      description={
        <span className="flex flex-wrap items-center gap-xs">
          <Address value={props.wallet.vault} className="text-strong" />
          {props.vaultUnlabeled && (
            <NamePrompt row={vaultRow(props.wallet.vault)} commands={commands} />
          )}
        </span>
      }
    >
      <BalanceCards wallet={props.wallet} />
      <IntentPanel {...props} scope={{ kind: "wallet" }} />
      <div className="grid grid-cols-1 gap-xl pt-(--gap-lg) lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-xl">
          <Holdings holdings={props.wallet.holdings} before={props.before} commands={commands} />
          <Positions wallet={props.wallet} commands={commands} />
          <Collectibles wallet={props.wallet} commands={commands} />
        </div>
        <ActivityList activity={props.activity} wallet={props.wallet} />
      </div>
    </Page>
  );
}
