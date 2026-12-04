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

import { describeUnknown } from "@/devnet/errors";
import type { Owner } from "@/devnet/owner";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { type Funding, SETUP_STEPS, type Session, startSession } from "@/devnet/session";
import { enableTestKey, registerKeptTestKey, TEST_KEY_NAME } from "@/devnet/test-key";
import { ownerOf, walletClient } from "@/devnet/wallets";
import { formatAmount } from "@/tokens";
import { TextBox } from "./SignedText";

const BunkerIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

/// A text that the service rendered for a devnet send, with the recipient in the owner's address
/// book, so it shows by name. An address outside the book shows in full.
const SAMPLE = `chewing.glass/system.token.transfer@1.0.0

transfer 0.5 SOL from your vault to alice

Network: Devnet
Nonce: 0-FNrt8eUBR7BCVAcn3yUFSWuLNb82TMaSKMdzcQAppcKv
Valid: 2026-12-04 05:26:33 to 05:31:22 UTC`;

const SAMPLE_GUARANTEES = [
  "your vault sends at most 0.5 SOL",
  "nothing else leaves your vault",
  "alice receives at least 0.5 SOL",
];

const FAUCET = "https://faucet.solana.com";

function useWalletState() {
  return useSyncExternalStore(walletClient.wallet.subscribe, walletClient.wallet.getState);
}

/// Connects `wallet` through the plugin, which remembers it for the next load.
async function connectOwner(wallet: UiWallet | "test"): Promise<Owner> {
  const chosen = wallet === "test" ? await testKeyWallet() : wallet;
  await walletClient.wallet.connect(chosen);

  const connected = walletClient.wallet.getState().connected;
  if (connected === null) throw new Error(`${chosen.name} connected no account`);

  return ownerOf(connected);
}

async function testKeyWallet(): Promise<UiWallet> {
  await enableTestKey();

  const found = walletClient.wallet
    .getState()
    .wallets.find((wallet) => wallet.name === TEST_KEY_NAME);
  if (found === undefined) throw new Error("the test key did not register");

  return found;
}

/// One setup run at a time. A retry, or leaving the page, aborts the run in flight.
function useSetup(onDone: (session: Session) => void) {
  const [step, setStep] = useState(0);
  const [funding, setFunding] = useState<Funding | null>(null);
  const controller = useRef<AbortController | null>(null);

  useEffect(() => () => controller.current?.abort(), []);

  const setup = useMutation({
    mutationFn: async (wallet: UiWallet | "test" | Owner) => {
      controller.current?.abort();
      const run = new AbortController();
      controller.current = run;
      setFunding(null);
      setStep(0);

      const owner =
        typeof wallet === "object" && "signMessage" in wallet ? wallet : await connectOwner(wallet);
      return startSession(owner, {
        onStep: (next) => {
          setStep(next);
          setFunding(null);
        },
        onNeedsFunds: setFunding,
        signal: run.signal,
      });
    },
    onSuccess: onDone,
  });

  const retry = () => {
    controller.current?.abort();
    setup.reset();
  };

  return { setup, step, funding, retry };
}

export function Connect({ onDone }: { onDone: (session: Session) => void }) {
  const state = useWalletState();
  const wallets = state.wallets.filter((wallet) => wallet.features.includes("solana:signMessage"));
  const { setup, step, funding, retry } = useSetup(onDone);
  const warmingUp = state.status === "pending" || state.status === "reconnecting";

  useEffect(() => {
    void registerKeptTestKey();
  }, []);

  // A wallet that the plugin reconnected on load opens the session with no click.
  useEffect(() => {
    if (state.status === "connected" && state.connected !== null && setup.isIdle) {
      setup.mutate(ownerOf(state.connected));
    }
  }, [state.status, state.connected, setup.isIdle, setup.mutate]);

  return (
    <div className="mx-auto flex min-h-dvh w-full max-w-lg flex-col gap-3xl py-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] lg:max-w-(--container-lg)">
      <header className="flex items-center gap-xs">
        <Avatar.Root shape="square" size="md" className="bg-brand text-on-brand">
          <BunkerIcon aria-hidden />
        </Avatar.Root>
        <span className="type-body-md-strong text-strong">Bunker</span>
        <Badge size="sm" tone="warning">
          Devnet
        </Badge>
      </header>

      <main className="grid flex-1 grid-cols-1 items-center gap-3xl lg:grid-cols-2">
        <section className="flex flex-col gap-xl" aria-labelledby="connect-title">
          <div className="flex flex-col gap-md">
            <h1 id="connect-title" className="type-display-md text-strong">
              See exactly what you sign
            </h1>
            <p className="type-body-lg text-subtle">
              Pick what you want to do. Your wallet shows you what will happen onchain in plain
              words, and the chain checks that the transaction does only that.
            </p>
          </div>
          {warmingUp ? (
            <p className="flex items-center gap-xs type-body-md text-subtle">
              <Spinner aria-hidden /> Reconnecting your wallet…
            </p>
          ) : setup.isIdle ? (
            <WalletChoices wallets={wallets} onChoose={setup.mutate} />
          ) : (
            <SetupProgress
              step={step}
              funding={setup.isPending ? funding : null}
              failure={setup.isError ? describeUnknown(setup.error) : null}
              onRetry={retry}
            />
          )}
        </section>

        <Card.Root variant="elevated" size="sm" aria-label="An example of what you sign">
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
        </Card.Root>
      </main>

      <p className="type-body-xs text-subtle">
        A devnet demo of unaudited programs. Use test tokens only. Connecting shares your address. A
        wallet with devnet SOL is asked to fund this page, and signs nothing else.
      </p>
    </div>
  );
}

/// One button that lists the wallets the browser registers, as Solana dapps do. A browser with none
/// can still try the page with a key that the page makes.
function WalletChoices(props: {
  wallets: readonly UiWallet[];
  onChoose: (wallet: UiWallet | "test") => void;
}) {
  return (
    <Menu.Root>
      <Menu.Trigger render={<Button size="lg" className="self-start" />}>
        <RiWallet3Line className="size-icon-md" aria-hidden />
        Connect wallet
        <RiArrowDownSLine className="size-icon-md" aria-hidden />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner side="bottom" align="start">
          <Menu.Popup className="min-w-64">
            {props.wallets.filter((wallet) => wallet.name !== TEST_KEY_NAME).length === 0 ? (
              <p className="px-sm py-xs type-body-sm text-subtle">
                No Solana wallet found in this browser
              </p>
            ) : (
              props.wallets
                .filter((wallet) => wallet.name !== TEST_KEY_NAME)
                .map((wallet) => (
                  <Menu.Item key={wallet.name} onClick={() => props.onChoose(wallet)}>
                    <img src={wallet.icon} alt="" className="size-icon-lg rounded-sm" />
                    {wallet.name}
                  </Menu.Item>
                ))
            )}
            <Menu.Separator />
            <Menu.Item onClick={() => props.onChoose("test")}>
              <RiKey2Line className="size-icon-lg text-subtle" aria-hidden />
              Try it without a wallet
            </Menu.Item>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

function SetupProgress(props: {
  step: number;
  funding: Funding | null;
  failure: string | null;
  onRetry: () => void;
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
      {props.funding?.kind === "faucet" && (
        <FundingRequest
          address={props.funding.address}
          walletFailure={props.funding.walletFailure}
        />
      )}
      {props.funding?.kind === "wallet" && <WalletFunding lamports={props.funding.lamports} />}
      {props.failure !== null && (
        <Alert.Root tone="danger">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Alert.Title>{SETUP_STEPS[props.step] ?? "Setup"} failed</Alert.Title>
            <Alert.Description>{props.failure}</Alert.Description>
          </div>
          <Button size="sm" variant="secondary" onClick={props.onRetry}>
            Try again
          </Button>
        </Alert.Root>
      )}
    </div>
  );
}

/// The owner's wallet holds devnet SOL, so it funds the page's fee payer in one transfer.
function WalletFunding({ lamports }: { lamports: bigint }) {
  return (
    <section
      className="flex flex-col gap-xs rounded-card border border-default p-md"
      aria-label="Fund this page from your wallet"
    >
      <span className="type-body-md-strong text-strong">Approve the transfer in your wallet</span>
      <p className="type-body-sm text-subtle">
        Your wallet sends {formatAmount(Number(lamports) / LAMPORTS_PER_SOL)} devnet SOL to this
        page's fee payer. It pays fees, and the page moves the rest into your vault.
      </p>
      <span className="flex items-center gap-xs type-body-sm text-subtle">
        <Spinner aria-hidden />
        Waiting for your wallet
      </span>
    </section>
  );
}

/// Public devnet closed its RPC faucet. The person funds the page's fee payer at the web faucet, and
/// the page moves the spare SOL into the vault.
function FundingRequest(props: { address: string; walletFailure: string | null }) {
  return (
    <section
      className="flex flex-col gap-xs rounded-card border border-default p-md"
      aria-label="Fund this page"
    >
      <span className="type-body-md-strong text-strong">Fund this page with devnet SOL</span>
      {props.walletFailure !== null && (
        <p className="type-body-sm text-danger">
          Your wallet did not fund it: {props.walletFailure}
        </p>
      )}
      <p className="type-body-sm text-subtle">
        Get devnet SOL for this address at the faucet. It pays fees, and the page moves the rest
        into your vault. Your wallet holds nothing here.
      </p>
      <Address value={props.address} variant="field" />
      <Link href={FAUCET}>Open faucet.solana.com</Link>
      <span className="flex items-center gap-xs type-body-sm text-subtle">
        <Spinner aria-hidden />
        Waiting for SOL to arrive
      </span>
    </section>
  );
}
