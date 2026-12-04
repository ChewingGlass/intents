import { Address } from "@solana/ui/address";
import { Button } from "@solana/ui/button";
import { Timeline } from "@solana/ui/timeline";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { StartedAction } from "@/command/grammar";
import { cancelUnsentTexts } from "@/devnet/cancel";
import { describeUnknown } from "@/devnet/errors";
import { savedOrganizations, saveOrganizations } from "@/devnet/organizations";
import {
  bookKey,
  MULTISIGS_KEY,
  multisigKey,
  useBook,
  useMultisigs,
  useOffered,
  useValidators,
  useVault,
  vaultKey,
} from "@/devnet/queries";
import { savedMultisigs, saveMultisigs } from "@/devnet/saved-multisigs";
import type { Session } from "@/devnet/session";
import { SessionContext } from "@/devnet/session-context";
import { walletClient } from "@/devnet/wallets";
import { Connect } from "./Connect";
import { ContactsPage } from "./Contacts";
import {
  type Activity,
  actionOf,
  INITIAL_WALLET,
  type Landed,
  landedOnDevnet,
  type MultisigAccount,
  now,
  type WalletState,
} from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { MultisigPage } from "./Multisig";
import { JoinMultisig } from "./MultisigJoin";
import { BalanceCards, Collectibles, Positions } from "./Overview";
import { AppSidebar, hashOf, Page, type Route, routeOf } from "./Shell";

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
  vaultError: string | null;
  /** The names of added multisigs that devnet has not answered for yet. */
  readingMultisigs: string[];
  onLanded: (landed: Landed) => void;
  addMultisig: (multisig: MultisigAccount, created: boolean) => void;
}

/// The wallet as the pages show it: the vault and its multisigs read from devnet, and the activity
/// that the page keeps.
function useSessionWallet(session: Session, organizations: readonly string[]): SessionWallet {
  const queryClient = useQueryClient();
  const [saved, setSaved] = useState(() => savedMultisigs(session.bunker.vault));
  const [activity, setActivity] = useState<Activity[]>([]);
  const vault = useVault(session.bunker.vault);
  const book = useBook(session.bunker.vault);
  const validators = useValidators();
  const offered = useOffered(organizations);
  const multisigReads = useMultisigs(
    saved.map((entry) => entry.address),
    session.bunker.vault,
    session.payer.address
  );
  const reading = vault.data;
  const multisigs = saved.flatMap((entry, at) => {
    const read = multisigReads[at]?.data;
    return read === undefined ? [] : [{ ...read, name: entry.name }];
  });

  const wallet: WalletState = {
    ...INITIAL_WALLET,
    multisigs,
    holdings: reading?.holdings ?? [],
    earn: reading?.earn ?? [],
    liquid: reading?.liquid ?? [],
    stakes: reading?.stakes ?? [],
    validators: validators.data ?? [],
    collectibles: reading?.collectibles ?? [],
    mintable: reading?.mintable ?? [],
    coins: reading?.coins ?? [],
    book: book.data ?? [],
    offered: offered.data ?? null,
    vault: session.bunker.vault,
    owner: session.owner.account.address,
    ownerWallet: session.owner.wallet.name,
    feePayer: session.payer.address,
  };

  const onLanded = (landed: Landed) => {
    setActivity((current) => [landed.activity, ...current]);
    void queryClient.invalidateQueries({ queryKey: vaultKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: bookKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: MULTISIGS_KEY });
  };

  const addMultisig = (multisig: MultisigAccount, created: boolean) => {
    const { name, ...read } = multisig;
    const next = [...saved, { name, address: multisig.address }];
    queryClient.setQueryData(multisigKey(multisig.address), read);
    setSaved(next);
    saveMultisigs(session.bunker.vault, next);

    const title = created ? `Created ${multisig.name}` : `Added ${multisig.name}`;
    const description = `${multisig.threshold} of ${multisig.members.length} multisig`;
    setActivity((current) => [{ title, description, time: now() }, ...current]);
  };

  const failure =
    vault.error ??
    validators.error ??
    multisigReads.find((read) => read.error !== null)?.error ??
    null;
  const vaultError = failure === null ? null : describeUnknown(failure);
  const readingMultisigs = saved
    .filter((_, at) => multisigReads[at]?.isPending ?? false)
    .map((entry) => entry.name);

  return { wallet, activity, vaultError, readingMultisigs, onLanded, addMultisig };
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
  const { wallet, activity, vaultError, readingMultisigs, onLanded, addMultisig } =
    useSessionWallet(session, organizations);
  const chooseOrganizations = (chosen: readonly string[]) => {
    saveOrganizations(chosen);
    setOrganizations(chosen);
  };
  const shared = { developer, wallet, onLanded };
  const cancelling = useCancel(session, onLanded);
  const multisig =
    route.page === "multisig" ? wallet.multisigs.find((m) => m.name === route.name) : undefined;
  const reading = route.page === "multisig" && readingMultisigs.includes(route.name);

  const onAdd = (added: MultisigAccount, created: boolean) => {
    addMultisig(added, created);
    props.onRoute({ page: "multisig", name: added.name });
  };

  return (
    <div className="flex min-h-dvh max-md:flex-col">
      <AppSidebar
        route={route}
        wallet={wallet}
        developer={developer}
        onDeveloper={setDeveloper}
        organizations={organizations}
        onOrganizations={chooseOrganizations}
        onCancelTexts={() => cancelling.mutate()}
        onDisconnect={props.onDisconnect}
      />
      <main className="flex min-w-0 flex-1 flex-col gap-xl py-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:pt-xs max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]">
        <Notices
          vaultError={vaultError}
          cancel={
            cancelling.isPending
              ? "Cancelling every unsent text…"
              : cancelling.isError
                ? `The cancel failed: ${describeUnknown(cancelling.error)}`
                : null
          }
        />
        {route.page === "wallet" && <WalletPage {...shared} activity={activity} />}
        {route.page === "contacts" && <ContactsPage {...shared} />}
        {reading && route.page === "multisig" && (
          <Page title={route.name} description="Reading it from devnet…">
            {null}
          </Page>
        )}
        {(route.page === "join" ||
          (route.page === "multisig" && multisig === undefined && !reading)) && (
          <JoinMultisig wallet={wallet} developer={developer} onAdd={onAdd} />
        )}
        {multisig !== undefined && (
          <MultisigPage key={multisig.name} {...shared} multisig={multisig} />
        )}
        <p className="mt-auto type-body-xs text-subtle">
          A devnet demo. Its programs are unaudited, so only use it with test tokens.
        </p>
      </main>
    </div>
  );
}

function Notices(props: { vaultError: string | null; cancel: string | null }) {
  return (
    <>
      {props.vaultError !== null && (
        <p className="type-body-xs text-danger">Devnet did not answer: {props.vaultError}</p>
      )}
      {props.cancel !== null && <p className="type-body-xs text-subtle">{props.cancel}</p>}
    </>
  );
}

/// The owner's cancel of every unsent text. It moves every lane, so each open preview plans again.
function useCancel(session: Session, onLanded: (landed: Landed) => void) {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: () => cancelUnsentTexts(session),
    onSuccess: (signature) => {
      onLanded(landedOnDevnet("Cancelled every unsent text", signature));
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
    },
  });
}

function WalletPage(props: {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  activity: Activity[];
}) {
  const [picked, setPicked] = useState<StartedAction | null>(null);
  const trade = (label: string, slots: { token: string; toToken: string }) => (
    <Button
      size="sm"
      variant="secondary"
      disabled={picked !== null}
      onClick={() =>
        setPicked({
          id: `swap-${label}-${slots.token}-${slots.toToken}`,
          label,
          action: actionOf("swap"),
          slots,
        })
      }
    >
      {label}
    </Button>
  );
  const coinActions = (symbol: string) =>
    props.wallet.coins.some((coin) => coin.symbol === symbol) ? (
      <>
        {trade("Buy", { token: "SOL", toToken: symbol })}
        {trade("Sell", { token: symbol, toToken: "SOL" })}
      </>
    ) : null;

  return (
    <Page
      title="Wallet"
      description={<Address value={props.wallet.vault} className="text-strong" />}
    >
      <BalanceCards wallet={props.wallet} />
      <IntentPanel
        {...props}
        scope={{ kind: "wallet" }}
        title="I want to…"
        description="Your wallet shows you exactly what will happen onchain, and that is what you sign."
        picked={picked}
        onPick={setPicked}
      />
      <div className="grid grid-cols-1 gap-xl lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-xl">
          <Holdings
            holdings={props.wallet.holdings}
            actions={(holding) => coinActions(holding.symbol)}
          />
          <Positions wallet={props.wallet} busy={picked !== null} onPick={setPicked} />
          <Collectibles wallet={props.wallet} />
        </div>
        <ActivityList activity={props.activity} />
      </div>
    </Page>
  );
}

function ActivityList({ activity }: { activity: Activity[] }) {
  return (
    <section className="flex flex-col gap-xs" aria-labelledby="activity">
      <h2 id="activity" className="type-heading-xs text-strong">
        Activity
      </h2>
      {activity.length === 0 && (
        <p className="type-body-sm text-subtle">What you do in this session shows here.</p>
      )}
      <Timeline.Root line aria-label="Activity">
        {activity.map((entry) => (
          <Timeline.Item key={`${entry.time}-${entry.title}`}>
            <Timeline.Indicator />
            <Timeline.Content>
              <Timeline.Title>{entry.title}</Timeline.Title>
              <Timeline.Description>{entry.description}</Timeline.Description>
            </Timeline.Content>
            <Timeline.Time>{entry.time}</Timeline.Time>
          </Timeline.Item>
        ))}
      </Timeline.Root>
    </section>
  );
}
