import type { KeptOutput } from "@sdp/intents-client/service";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { cancelUnsentTexts } from "@/devnet/cancel";
import { describeUnknown } from "@/devnet/errors";
import { savedOrganizations, saveOrganizations } from "@/devnet/organizations";
import {
  bookKey,
  historyKey,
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
import { SCOPE_LABEL_KIND } from "@/model/live";
import { ActivityList } from "./Activity";
import { short } from "./addresses";
import { Connect } from "./Connect";
import { ContactsPage } from "./Contacts";
import {
  type Activity,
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
import { BalanceHero, Collectibles, Positions } from "./Overview";
import { Header, hashOf, Page, type Route, routeOf } from "./Shell";
import type { Holding } from "./tokens";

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
  const [before, setBefore] = useState<Holding[] | null>(null);
  const offered = useOffered(organizations);
  const vault = useVault(session.bunker.vault, offered.data);
  const book = useBook(session.bunker.vault);
  const validators = useValidators();
  const multisigReads = useMultisigs(
    saved.map((entry) => entry.address),
    offered.data
  );
  const reading = vault.data;
  const multisigs = saved.flatMap((entry, at) => {
    const read = multisigReads[at]?.data;
    return read === undefined ? [] : [{ ...read, name: entry.name }];
  });

  const wallet: WalletState = {
    multisigs,
    holdings: reading?.holdings ?? [],
    earn: reading?.earn ?? [],
    liquid: reading?.liquid ?? [],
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
    keepCreated(landed.kept);
    void queryClient.invalidateQueries({ queryKey: vaultKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: bookKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: historyKey(session.bunker.vault) });
    void queryClient.invalidateQueries({ queryKey: MULTISIGS_KEY });
  };

  /// A new account of a kind that the page keeps joins its list, such as a multisig that a
  /// `multisig.create` output names. The kinds come from the interfaces' outputs, not the actions.
  const keepCreated = (kept: KeptOutput[]) => {
    const multisigs = kept
      .filter((output) => output.kind === SCOPE_LABEL_KIND)
      .filter((output) => !saved.some((entry) => entry.address === output.value))
      .map((output) => ({ name: `multisig ${short(output.value)}`, address: output.value }));
    if (multisigs.length === 0) return;

    const next = [...saved, ...multisigs];
    setSaved(next);
    saveMultisigs(session.bunker.vault, next);
  };

  const addMultisig = (multisig: MultisigAccount, created: boolean) => {
    const { name, ...read } = multisig;
    const others = saved.filter((entry) => entry.address !== multisig.address);
    const next = [...others, { name, address: multisig.address }];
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

  return { wallet, activity, before, vaultError, readingMultisigs, onLanded, addMultisig };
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
  const { wallet, activity, before, vaultError, readingMultisigs, onLanded, addMultisig } =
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
    <div className="flex min-h-dvh flex-col">
      <Header
        route={route}
        wallet={wallet}
        developer={developer}
        onDeveloper={setDeveloper}
        organizations={organizations}
        onOrganizations={chooseOrganizations}
        onCancelTexts={() => cancelling.mutate()}
        onDisconnect={props.onDisconnect}
      />
      <main className="mx-auto flex w-full max-w-[1040px] min-w-0 flex-1 flex-col gap-8 px-[clamp(16px,4vw,48px)] pt-10 pb-16 max-[600px]:pt-6">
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
        {route.page === "wallet" && <WalletPage {...shared} activity={activity} before={before} />}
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
        <p className="mt-auto text-[13px] text-bk-muted">
          A devnet demo. Its programs are unaudited, so use it only with test tokens.
        </p>
      </main>
    </div>
  );
}

function Notices(props: { vaultError: string | null; cancel: string | null }) {
  return (
    <>
      {props.vaultError !== null && (
        <p className="text-[13px] text-bk-danger">Devnet did not answer: {props.vaultError}</p>
      )}
      {props.cancel !== null && <p className="text-[13px] text-bk-subtle">{props.cancel}</p>}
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

const CARD = "flex min-w-0 flex-col gap-1 rounded-[16px] border border-bk-line bg-bk-surface p-5";

function WalletPage(props: {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  activity: Activity[];
  before: Holding[] | null;
}) {
  return (
    <>
      <BalanceHero wallet={props.wallet} />
      <IntentPanel {...props} scope={{ kind: "wallet" }} />
      <div className="grid grid-cols-[repeat(auto-fit,minmax(300px,1fr))] gap-6 max-[600px]:grid-cols-1">
        <section aria-label="Holdings" className={CARD}>
          <Holdings holdings={props.wallet.holdings} before={props.before} />
          <Positions wallet={props.wallet} />
        </section>
        <section aria-label="Activity" className={CARD}>
          <ActivityList activity={props.activity} wallet={props.wallet} />
        </section>
      </div>
      <Collectibles wallet={props.wallet} />
    </>
  );
}
