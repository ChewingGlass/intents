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
import { useMutation } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

import { describeUnknown } from "@/devnet/errors";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { type Funding, SETUP_STEPS, type Session, startSession } from "@/devnet/session";
import { formatAmount } from "@/tokens";
import { TextBox } from "./SignedText";

const BunkerIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

/// A text that the service rendered for a devnet send, with the recipient in the owner's address
/// book, so it shows by name. An address outside the book shows in full.
const SAMPLE = `chewing.glass/system.token.transfer@1.0.0

transfer 0.5 SOL from 6wyWk51EFWgu5MTwWLSDuDWfgSvrXfQVsfFJvbAxC1ru to alice

Checked: guarantees, instructions
Rent: up to 0 SOL from 6wyWk51EFWgu5MTwWLSDuDWfgSvrXfQVsfFJvbAxC1ru
Network: Devnet
Bunker: 6wyWk51EFWgu5MTwWLSDuDWfgSvrXfQVsfFJvbAxC1ru

Nonce: 0-FNrt8eUBR7BCVAcn3yUFSWuLNb82TMaSKMdzcQAppcKv
Valid from: 2026-12-04T05:26:33Z
Expires: 2026-12-04T05:31:22Z`;

const SAMPLE_GUARANTEES = [
  "your vault sends at most 0.5 SOL",
  "nothing else leaves your vault",
  "alice receives at least 0.5 SOL",
];

const FAUCET = "https://faucet.solana.com";

/// The wallets that the browser registers. A browser with none can still try the wallet with a key
/// that the page makes and holds in memory.
function useWallets(): StandardWallet[] {
  const [wallets, setWallets] = useState<StandardWallet[]>([]);

  useEffect(() => watchWallets(setWallets), []);

  return wallets.filter((wallet) => "solana:signMessage" in wallet.features);
}

/// One setup run at a time. A retry, or leaving the page, aborts the run in flight.
function useSetup(onDone: (session: Session) => void) {
  const [step, setStep] = useState(0);
  const [funding, setFunding] = useState<Funding | null>(null);
  const controller = useRef<AbortController | null>(null);

  useEffect(() => () => controller.current?.abort(), []);

  const setup = useMutation({
    mutationFn: async (wallet: StandardWallet | "test") => {
      controller.current?.abort();
      const run = new AbortController();
      controller.current = run;
      setFunding(null);

      const chosen = wallet === "test" ? await createTestWallet() : wallet;
      return startSession(chosen, {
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
  const wallets = useWallets();
  const { setup, step, funding, retry } = useSetup(onDone);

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
          {setup.isIdle ? (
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
