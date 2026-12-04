import { RiCheckLine, RiShieldKeyholeFill, RiShieldKeyholeLine } from "@remixicon/react";
import { type StandardWallet, watchWallets } from "@sdp/intents-client/browser-wallet";
import { createTestWallet } from "@sdp/intents-client/test-wallet";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { List } from "@solana/ui/list";
import { Spinner } from "@solana/ui/spinner";
import { useEffect, useRef, useState } from "react";

import { SETUP_STEPS, type Session, startSession } from "@/devnet/session";

const BunkerIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

const SAMPLE = `chewing.glass/splToken.transfer@1.0.0

transfer 25 USDC from your bunker vault to alice (8fJ2…kq1P)

Checked: guarantees, instructions
Network: Devnet`;

const SAMPLE_GUARANTEES = ["alice receives at least 25 USDC", "No other token leaves your vault"];

const FAUCET = "https://faucet.solana.com";

type Setup =
  | { state: "idle" }
  | { state: "running"; step: number; funding: string | null }
  | { state: "failed"; step: number; message: string };

/// The wallets that the browser registers. A browser with none can still try the wallet with a key
/// that the page makes and holds in memory.
function useWallets(): StandardWallet[] {
  const [wallets, setWallets] = useState<StandardWallet[]>([]);

  useEffect(() => watchWallets(setWallets), []);

  return wallets.filter((wallet) => "solana:signMessage" in wallet.features);
}

/// One setup run at a time. A retry, or leaving the page, cancels the run in flight.
function useSetup(onDone: (session: Session) => void) {
  const [setup, setSetup] = useState<Setup>({ state: "idle" });
  const run = useRef(0);

  useEffect(
    () => () => {
      run.current += 1;
    },
    []
  );

  const start = async (wallet: StandardWallet | "test") => {
    const id = ++run.current;
    let step = 0;
    try {
      const chosen = wallet === "test" ? await createTestWallet() : wallet;
      const session = await startSession(chosen, {
        onStep: (next) => {
          step = next;
          setSetup({ state: "running", step: next, funding: null });
        },
        onNeedsFunds: (address) => setSetup({ state: "running", step, funding: address }),
        cancelled: () => run.current !== id,
      });
      if (run.current === id) onDone(session);
    } catch (error) {
      if (run.current !== id) return;
      setSetup({
        state: "failed",
        step,
        message: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const retry = () => {
    run.current += 1;
    setSetup({ state: "idle" });
  };

  return { setup, start, retry };
}

export function Connect({ onDone }: { onDone: (session: Session) => void }) {
  const wallets = useWallets();
  const { setup, start, retry } = useSetup(onDone);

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
          {setup.state === "idle" ? (
            <WalletChoices wallets={wallets} onChoose={start} />
          ) : (
            <SetupProgress setup={setup} onRetry={retry} />
          )}
        </section>

        <Card.Root variant="elevated" size="sm" aria-label="An example of what you sign">
          <Card.Description>Phantom shows you</Card.Description>
          <pre className="signed-text rounded-item bg-emphasized px-md py-sm type-mono-sm text-strong">
            {SAMPLE}
          </pre>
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
        A devnet demo of unaudited programs. Use test tokens only. Connecting shares your address
        and signs nothing.
      </p>
    </div>
  );
}

function WalletChoices(props: {
  wallets: StandardWallet[];
  onChoose: (wallet: StandardWallet | "test") => void;
}) {
  return (
    <div className="flex flex-wrap gap-xs">
      {props.wallets.map((wallet) => (
        <Button key={wallet.name} size="lg" onClick={() => props.onChoose(wallet)}>
          Connect {wallet.name}
        </Button>
      ))}
      <Button
        size="lg"
        variant={props.wallets.length === 0 ? "primary" : "secondary"}
        onClick={() => props.onChoose("test")}
      >
        Try it without a wallet
      </Button>
    </div>
  );
}

function SetupProgress(props: { setup: Exclude<Setup, { state: "idle" }>; onRetry: () => void }) {
  const { setup } = props;

  return (
    <div className="flex flex-col gap-md">
      <List.Root aria-label="Setting up">
        {SETUP_STEPS.map((label, index) => (
          <List.Item key={label}>
            <List.Media>
              {index < setup.step ? (
                <RiCheckLine className="size-icon-md text-success" aria-hidden />
              ) : index === setup.step && setup.state === "running" ? (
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
      {setup.state === "running" && setup.funding !== null && (
        <FundingRequest address={setup.funding} />
      )}
      {setup.state === "failed" && (
        <Alert.Root tone="danger">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Alert.Title>{SETUP_STEPS[setup.step] ?? "Setup"} failed</Alert.Title>
            <Alert.Description>{setup.message}.</Alert.Description>
          </div>
          <Button size="sm" variant="secondary" onClick={props.onRetry}>
            Try again
          </Button>
        </Alert.Root>
      )}
    </div>
  );
}

/// Public devnet closed its RPC faucet. The person funds the page's fee payer at the web faucet, and
/// the page moves the spare SOL into the vault.
function FundingRequest({ address }: { address: string }) {
  return (
    <section
      className="flex flex-col gap-xs rounded-card border border-default p-md"
      aria-label="Fund this page"
    >
      <span className="type-body-md-strong text-strong">Fund this page with devnet SOL</span>
      <p className="type-body-sm text-subtle">
        Get devnet SOL for this address at the faucet. It pays fees, and the page moves the rest
        into your vault. Your wallet holds nothing here.
      </p>
      <Address value={address} variant="field" />
      <Link href={FAUCET}>Open faucet.solana.com</Link>
      <span className="flex items-center gap-xs type-body-sm text-subtle">
        <Spinner aria-hidden />
        Waiting for SOL to arrive
      </span>
    </section>
  );
}
