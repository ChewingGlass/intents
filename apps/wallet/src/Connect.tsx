import { formatAmount } from "@intents/command/model/holdings";
import {
  RiArrowDownSLine,
  RiCheckLine,
  RiKey2Line,
  RiShieldKeyholeFill,
  RiShieldKeyholeLine,
  RiWallet3Line,
} from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { List } from "@solana/ui/list";
import { Menu } from "@solana/ui/menu";
import { Spinner } from "@solana/ui/spinner";
import { useMutation } from "@tanstack/react-query";
import type { UiWallet } from "@wallet-standard/ui";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { type ExplorerLink, explorerLinks } from "@/devnet/config";
import { addressToFund, DevnetError, describeUnknown, failedTransaction } from "@/devnet/errors";
import type { OwnerSigner } from "@/devnet/owner";
import { SIGN_OWNER_TEXT } from "@/devnet/owner-text-wallet";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import type { NewWalletScope } from "@/devnet/scope-choice";
import { type Funding, SETUP_STEPS, type Session } from "@/devnet/session";
import { startSession } from "@/devnet/start-session";
import { enableTestKey, isTestKeyWallet, registerKeptTestKey } from "@/devnet/test-key";
import {
  type Connection,
  connectWallet,
  ownerOf,
  remembersWallet,
  walletClient,
} from "@/devnet/wallets";
import { Onboarding, type OnboardingMode } from "@/onboarding/Onboarding";
import { registerKeptOwnerWallet } from "@/onboarding/owner-key";
import { ScopePrompt } from "@/onboarding/ScopePrompt";
import { Panel } from "@/Panel";
import { ShellSkeleton } from "./ShellSkeleton";
import { TextBox } from "./SignedText";
import { ExplorerLinks } from "./TransactionFailure";

const BrandIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

/// A text that the service rendered for a devnet send, with the vault and the recipient in the
/// owner's address book, so they show by name. An address outside the book shows in full. The relay
/// line names the fee that the vault pays Kora.
const SAMPLE = `solana.org/system.token.transfer@1.0.0

transfer 0.5 SOL from "my vault" to alice

Relay: 0.000005 SOL to A3oZgzSpuCm6sKnGWpURQc8vLdxrWGmWRVg4S9cVhWPx
Network: Devnet
Nonce: 0-FNrt8eUBR7BCVAcn3yUFSWuLNb82TMaSKMdzcQAppcKv
Valid: until 05:28:33 UTC`;

const SAMPLE_GUARANTEES = [
  "At most 0.5 SOL leaves my vault, plus account rent",
  "No other SOL or token leaves my vault, nor SOL from an account that it can withdraw or close, except account rent, and its token accounts keep their owner and close authority without granting any new or larger delegation",
  "At least 0.5 SOL arrives in alice",
];

const FAUCET = "https://faucet.solana.com";

function useWalletState() {
  return useSyncExternalStore(walletClient.wallet.subscribe, walletClient.wallet.getState);
}

async function connectOwner(wallet: UiWallet | "test"): Promise<OwnerSigner> {
  return connectWallet(wallet === "test" ? await testKeyWallet() : wallet);
}

async function testKeyWallet(): Promise<UiWallet> {
  const name = await enableTestKey();

  const found = walletClient.wallet.getState().wallets.find((wallet) => wallet.name === name);
  if (found === undefined)
    throw new Error("The test key did not load. Reload the page and try again.");

  return found;
}

/// One setup run at a time. A retry, or leaving the page, aborts the run in flight.
function useSetup(onDone: (session: Session) => void) {
  const [step, setStep] = useState(0);
  const [funding, setFunding] = useState<Funding | null>(null);
  const [scopeAnswer, setScopeAnswer] = useState<((scope: NewWalletScope) => void) | null>(null);
  const controller = useRef<AbortController | null>(null);

  useEffect(() => () => controller.current?.abort(), []);

  const setup = useMutation({
    mutationFn: async (wallet: UiWallet | "test" | Connection) => {
      controller.current?.abort();
      const run = new AbortController();
      controller.current = run;
      setFunding(null);
      setScopeAnswer(null);
      setStep(0);

      const owner =
        typeof wallet === "object" && "account" in wallet
          ? ownerOf(wallet)
          : await connectOwner(wallet);
      return startSession(owner, {
        onStep: (next) => {
          setStep(next);
          setFunding(null);
        },
        onNeedsFunds: setFunding,
        askScope: () =>
          new Promise<NewWalletScope>((resolve, reject) => {
            setScopeAnswer(() => (scope: NewWalletScope) => {
              setScopeAnswer(null);
              resolve(scope);
            });
            run.signal.addEventListener("abort", () => reject(new Error("Setup stopped.")), {
              once: true,
            });
          }),
        signal: run.signal,
      });
    },
    onSuccess: onDone,
  });

  const retry = () => {
    controller.current?.abort();
    setup.reset();
  };

  return { setup, step, funding, scopeAnswer, retry };
}

export function Connect({ onDone }: { onDone: (session: Session) => void }) {
  const state = useWalletState();
  const wallets = state.wallets.filter(
    (wallet) =>
      wallet.features.includes("solana:signMessage") || wallet.features.includes(SIGN_OWNER_TEXT)
  );
  const { setup, step, funding, scopeAnswer, retry } = useSetup(onDone);
  const [onboarding, setOnboarding] = useState<OnboardingMode | null>(null);
  const [returning] = useState(remembersWallet);
  const warmingUp = state.status === "pending" || state.status === "reconnecting";
  const reconnected = state.status === "connected" && setup.isIdle;

  useEffect(() => {
    void registerKeptTestKey().catch(() => null);
    void registerKeptOwnerWallet().catch(() => null);
  }, []);

  // A wallet that the plugin reconnected on load opens the session with no click. Onboarding
  // connects the wallet of its new key and opens the wallet itself, so the session waits for it.
  useEffect(() => {
    if (
      onboarding === null &&
      state.status === "connected" &&
      state.connected !== null &&
      setup.isIdle
    ) {
      setup.mutate(state.connected);
    }
  }, [onboarding, state.status, state.connected, setup.isIdle, setup.mutate]);

  if (onboarding !== null)
    return <Onboarding start={onboarding} onClose={() => setOnboarding(null)} />;

  // A returning person waits for the remembered wallet without the connect page. The page shows
  // once setup fails, asks for funds, or finds no wallet to reconnect.
  if (
    returning &&
    funding === null &&
    scopeAnswer === null &&
    (warmingUp || reconnected || setup.isPending)
  )
    return <ShellSkeleton />;

  // The reconnected wallet would fail again on a retry, so restore leaves the failed setup first.
  const restore = () => {
    retry();
    setOnboarding("restore");
  };

  return (
    <div className="mx-auto flex min-h-dvh w-full max-w-lg flex-col gap-3xl py-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] lg:max-w-(--container-lg)">
      <header className="flex items-center gap-xs">
        <Avatar.Root shape="square" size="md" className="bg-brand text-on-brand">
          <BrandIcon aria-hidden />
        </Avatar.Root>
        <span className="type-body-md-strong text-strong">Bunker</span>
        <Badge size="sm" tone="warning">
          Devnet
        </Badge>
      </header>

      <main className="grid flex-1 grid-cols-1 items-start gap-3xl lg:grid-cols-2 lg:items-center">
        <section className="flex flex-col gap-xl" aria-labelledby="connect-title">
          <div className="flex flex-col gap-md">
            <h1 id="connect-title" className="type-display-md text-strong">
              See exactly what you sign
            </h1>
            <p className="type-body-lg text-subtle">
              Type what you want to do. You read it in plain words before you sign, and a program on
              Solana checks that the transaction does what it says.
            </p>
            <Link href="/primer" variant="standalone" color="neutral" className="self-start">
              How this works
            </Link>
          </div>
          {warmingUp ? (
            <p className="flex items-center gap-xs type-body-md text-subtle">
              <Spinner aria-hidden /> Reconnecting your wallet…
            </p>
          ) : setup.isIdle ? (
            <WalletChoices
              wallets={wallets}
              onChoose={setup.mutate}
              onOnboard={() => setOnboarding("choose")}
            />
          ) : (
            <SetupProgress
              step={step}
              funding={setup.isPending ? funding : null}
              onChooseScope={setup.isPending ? scopeAnswer : null}
              failure={setup.isError ? describeUnknown(setup.error) : null}
              fundAddress={addressToFund(setup.error)}
              failureLinks={setup.isError ? explorerLinks(failedTransaction(setup.error)) : []}
              onRetry={retry}
              onRestore={unregisteredOwnerKey(setup.error) ? restore : null}
            />
          )}
        </section>

        <Panel
          variant="elevated"
          size="sm"
          aria-label="An example of what you sign"
          className="max-lg:hidden"
        >
          <Card.Description>Wallet shows you</Card.Description>
          <TextBox text={SAMPLE} />
          <ul className="flex flex-col gap-1">
            {SAMPLE_GUARANTEES.map((guarantee) => (
              <li key={guarantee} className="flex items-start gap-xs type-body-sm text-strong">
                <RiCheckLine className="size-icon-sm shrink-0 text-success" aria-hidden />
                <span className="cap-trim">{guarantee}</span>
              </li>
            ))}
          </ul>
        </Panel>
      </main>

      <p className="type-body-xs text-subtle">
        A devnet demo of unaudited programs. Use test tokens only. Connecting shares your address.
        If your wallet has devnet SOL, it signs one transaction to open and fund your bunker. After
        that, it only signs messages.
      </p>
    </div>
  );
}

/// One button that lists the wallets the browser registers, as Solana dapps do. A browser with no
/// wallet extension leads with a new key, which the page makes.
export function WalletChoices(props: {
  wallets: readonly UiWallet[];
  onChoose: (wallet: UiWallet | "test") => void;
  onOnboard: () => void;
}) {
  const extensions = props.wallets.filter((wallet) => !isTestKeyWallet(wallet.name));
  const create = (
    <Button
      variant={extensions.length === 0 ? "primary" : "ghost"}
      size="lg"
      onClick={props.onOnboard}
    >
      Create a post-quantum key
    </Button>
  );

  return (
    <div className="flex flex-wrap items-center gap-xs">
      {extensions.length === 0 && create}
      <WalletMenu extensions={extensions} onChoose={props.onChoose} />
      {extensions.length > 0 && create}
    </div>
  );
}

function WalletMenu(props: {
  extensions: readonly UiWallet[];
  onChoose: (wallet: UiWallet | "test") => void;
}) {
  const none = props.extensions.length === 0;
  const withoutWallet = (
    <Menu.Item onClick={() => props.onChoose("test")}>
      <RiKey2Line className="size-icon-lg text-subtle" aria-hidden />
      Try it without a wallet
    </Menu.Item>
  );

  return (
    <Menu.Root>
      <Menu.Trigger
        render={
          <Button size="lg" variant={none ? "secondary" : "primary"} className="self-start" />
        }
      >
        <RiWallet3Line className="size-icon-md" aria-hidden />
        Connect wallet
        <RiArrowDownSLine className="size-icon-md" aria-hidden />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner side="bottom" align="start">
          <Menu.Popup className="min-w-64">
            {none ? withoutWallet : <WalletItems {...props} />}
            <Menu.Separator />
            {none ? (
              <p className="px-sm py-xs type-body-xs text-subtle">
                Install a Solana wallet extension to connect it here.
              </p>
            ) : (
              withoutWallet
            )}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

function WalletItems(props: {
  extensions: readonly UiWallet[];
  onChoose: (wallet: UiWallet | "test") => void;
}) {
  return props.extensions.map((wallet) => (
    <Menu.Item key={wallet.name} onClick={() => props.onChoose(wallet)}>
      <img src={wallet.icon} alt="" className="size-icon-lg rounded-sm" />
      {wallet.name}
    </Menu.Item>
  ));
}

function unregisteredOwnerKey(error: unknown): boolean {
  return error instanceof DevnetError && error.failure.kind === "unregisteredOwnerKey";
}

/// `onRestore` is set when the failure is an owner key that only a restore can register.
function SetupProgress(props: {
  step: number;
  funding: Funding | null;
  /// Set while setup waits for the scope of a new account.
  onChooseScope: ((scope: NewWalletScope) => void) | null;
  failure: string | null;
  /// The address that the failure asks the person to send SOL to.
  fundAddress: string | null;
  failureLinks: ExplorerLink[];
  onRetry: () => void;
  onRestore: (() => void) | null;
}) {
  return (
    <div className="flex flex-col gap-md">
      <List.Root aria-label="Setting up">
        {SETUP_STEPS.map((label, index) => (
          <List.Item key={label}>
            <List.Media>
              {index < props.step ? (
                <RiCheckLine className="size-icon-md text-success" aria-hidden />
              ) : index === props.step && props.failure === null ? (
                <Spinner aria-hidden />
              ) : (
                <span className="size-icon-md" aria-hidden />
              )}
            </List.Media>
            <List.Content>
              <List.Title>{label}</List.Title>
            </List.Content>
          </List.Item>
        ))}
      </List.Root>
      {props.onChooseScope !== null && <ScopePrompt onChoose={props.onChooseScope} />}
      {props.funding?.kind === "faucet" && (
        <FundingRequest
          vault={props.funding.vault}
          lamports={props.funding.lamports}
          walletFailure={props.funding.walletFailure}
        />
      )}
      {props.funding?.kind === "wallet" && <WalletFunding lamports={props.funding.lamports} />}
      {props.failure !== null && (
        <Alert.Root tone="danger">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Alert.Title>{SETUP_STEPS[props.step] ?? "Setup"} failed</Alert.Title>
            <Alert.Description>{props.failure}</Alert.Description>
            {props.fundAddress !== null && <Address value={props.fundAddress} variant="field" />}
            <ExplorerLinks links={props.failureLinks} />
          </div>
          {props.onRestore === null ? (
            <Button size="sm" variant="secondary" onClick={props.onRetry}>
              Try again
            </Button>
          ) : (
            <Button size="sm" variant="secondary" onClick={props.onRestore}>
              Restore from 24 words
            </Button>
          )}
        </Alert.Root>
      )}
    </div>
  );
}

/// The owner's wallet holds devnet SOL, so one transaction opens the vault and funds it.
function WalletFunding({ lamports }: { lamports: bigint }) {
  return (
    <section
      className="flex flex-col gap-xs rounded-card border border-default p-md"
      aria-label="Open your bunker from your wallet"
    >
      <span className="type-body-md-strong text-strong">Sign the transaction in your wallet</span>
      <p className="type-body-sm text-subtle">
        It opens your bunker and moves {formatAmount(Number(lamports) / LAMPORTS_PER_SOL)} devnet
        SOL into it. Your bunker pays relay fees and the rent for new accounts from this SOL. After
        this, your wallet only signs messages.
      </p>
      <span className="flex items-center gap-xs type-body-sm text-subtle">
        <Spinner aria-hidden />
        Waiting for your wallet
      </span>
    </section>
  );
}

/// Public devnet closed its RPC faucet. The person funds the vault at the web faucet, and the relay
/// then opens it.
function FundingRequest(props: { vault: string; lamports: bigint; walletFailure: string | null }) {
  return (
    <section
      className="flex flex-col gap-xs rounded-card border border-default p-md"
      aria-label="Fund your bunker"
    >
      <span className="type-body-md-strong text-strong">Fund your bunker with devnet SOL</span>
      {props.walletFailure !== null && (
        <p className="type-body-sm text-danger">
          Your wallet could not fund it: {props.walletFailure}
        </p>
      )}
      <p className="type-body-sm text-subtle">
        Send about {formatAmount(Number(props.lamports) / LAMPORTS_PER_SOL)} devnet SOL to this
        address from the faucet. Your bunker pays relay fees and the rent for new accounts from it.
      </p>
      <Address value={props.vault} variant="field" />
      <Link href={FAUCET}>Open faucet.solana.com</Link>
      <span className="flex items-center gap-xs type-body-sm text-subtle">
        <Spinner aria-hidden />
        Waiting for SOL to arrive
      </span>
    </section>
  );
}
