import {
  type Connected,
  connect,
  connectedWallet,
  derivationMessage,
  type StandardWallet,
  signMessage,
  watchWallets,
} from "@intents/client/browser-wallet";
import { verifySignature } from "@intents/client/owner-signature";
import { createTestWallet, isTestWallet } from "@intents/client/test-wallet";
import { RiArrowDownSLine, RiKey2Line } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Popover } from "@solana/ui/popover";
import { useEffect, useState } from "react";
import { bunkerMode } from "@/bunker";
import { BunkerSettings } from "@/components/BunkerSettings";
import { Notice } from "@/components/Notice";
import { Pending, Quiet } from "@/components/Pending";
import { Row, Rows } from "@/components/Plan";
import { Switch } from "@/components/Switch";
import { errorMessage } from "@/errors";
import { shortAddress } from "@/known";
import { entriesOf, NATIVE_MINT } from "@/names";
import {
  useBunker,
  useBunkerMode,
  useConnectedWallet,
  useListEntries,
  useMintFacts,
} from "@/queries";
import { LOCAL_STACK } from "@/rpc";
import { fundWallet, useFunded } from "@/surfnet-funding";

type Derivation =
  | { state: "idle" | "signing" }
  | { state: "done"; valid: boolean }
  | { state: "failed"; message: string };

function useWalletFunding(owner: string | null, onFailure: (failure: string) => void) {
  const listed = entriesOf("mint", useListEntries())
    .map((entry) => entry.address)
    .filter((mint) => mint !== NATIVE_MINT);
  const facts = useMintFacts(listed);
  const mints = listed.flatMap((mint) => {
    const program = facts.get(mint)?.program;
    return program === undefined ? [] : [{ mint, program }];
  });
  const mintsKey = mints.map((entry) => entry.mint).join(",");

  // biome-ignore lint/correctness/useExhaustiveDependencies: `mintsKey` names the mints.
  useEffect(() => {
    if (LOCAL_STACK && owner !== null && mints.length > 0)
      fundWallet(owner, mints).catch((error: unknown) => onFailure(String(error)));
  }, [owner, mintsKey, onFailure]);
}

/// The header's wallet menu: each wallet that registers through the Wallet Standard, a test key, and
/// Bunker mode. In Bunker mode the wallet signs the text of each intent, and its Vector wallet's
/// system wallet holds the funds. Otherwise it signs transactions from its own account. The surfnet funds both with
/// cheatcodes as soon as the wallet connects, so the wallet signs with a key that holds nothing on
/// mainnet.
export function WalletMenu() {
  const [failure, setFailure] = useState<string | null>(null);
  const connected = useConnectedWallet();
  const mode = useBunkerMode();
  const bunker = useBunker();
  const vector = bunker.data ?? null;
  const spender = mode ? (vector?.systemWallet ?? null) : (connected?.account.address ?? null);
  const funded = useFunded(spender);

  useWalletFunding(connected?.account.address ?? null, setFailure);
  useWalletFunding(vector?.systemWallet ?? null, setFailure);

  const connectWith = (load: () => Promise<StandardWallet>) => {
    setFailure(null);
    load()
      .then(connect)
      .then(connectedWallet.set)
      .catch((error: unknown) => setFailure(errorMessage(error)));
  };

  return (
    <Popover.Root>
      <Popover.Trigger
        render={
          <Button
            variant={connected === null ? "primary" : "secondary"}
            endIcon={<RiArrowDownSLine aria-hidden />}
            title={
              connected === null
                ? undefined
                : `${connected.wallet.name}${mode ? " bunker" : ""}, ${funded ? "funded" : "funding"} on the surfnet`
            }
          />
        }
      >
        {connected === null ? (
          "Connect wallet"
        ) : (
          <>
            me{" "}
            <span className="type-mono-sm">{spender === null ? "…" : shortAddress(spender)}</span>
          </>
        )}
        {mode && <Badge>bunker</Badge>}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner align="end">
          <Popover.Popup className="flex w-96 max-w-[calc(100vw-2*var(--padding-lg))] flex-col gap-md">
            {connected === null ? (
              <WalletChoices onConnect={connectWith} />
            ) : (
              <ConnectedWallet
                connected={connected}
                vault={mode ? (vector?.systemWallet ?? null) : null}
              />
            )}
            {failure !== null && <Notice tone="danger">{failure}</Notice>}
            {bunker.error !== null && <Notice tone="danger">{errorMessage(bunker.error)}</Notice>}
            <Switch
              label="Bunker mode"
              sub={
                mode
                  ? "The wallet signs the text that it shows. Its Vector wallet spends, and the wallet pays the fee."
                  : "The wallet signs the transaction. The page shows the message, and the chain checks it."
              }
              checked={mode}
              onChange={bunkerMode.set}
            />
            {mode && connected !== null && vector !== null && (
              <BunkerSettings key={vector.address} />
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/// Each wallet that registers, then the test key, which the page holds itself.
function WalletChoices(props: { onConnect: (load: () => Promise<StandardWallet>) => void }) {
  const [wallets, setWallets] = useState<StandardWallet[]>([]);

  useEffect(() => watchWallets(setWallets), []);

  return (
    <div className="flex flex-col gap-xs">
      {wallets.map((wallet) => (
        <Button
          key={wallet.name}
          variant="secondary"
          className="justify-start"
          startIcon={<img src={wallet.icon} alt="" width={20} height={20} />}
          onClick={() => props.onConnect(async () => wallet)}
        >
          {wallet.name}
        </Button>
      ))}
      {wallets.length === 0 && (
        <Quiet>
          No wallet extension registered. A wallet extension shows the text of each intent as it
          signs.
        </Quiet>
      )}
      <Button
        variant="secondary"
        className="justify-start"
        startIcon={<RiKey2Line aria-hidden />}
        onClick={() => props.onConnect(createTestWallet)}
      >
        Test key
      </Button>
    </div>
  );
}

function ConnectedWallet({ connected, vault }: { connected: Connected; vault: string | null }) {
  const [derivation, setDerivation] = useState<Derivation>({ state: "idle" });

  return (
    <>
      {isTestWallet(connected.wallet) && (
        <Notice tone="warning">
          Test key: the page holds this key and signs with no prompt. Install a wallet extension and
          reload to see the text in a real wallet.
        </Notice>
      )}
      <Rows label="Connected wallet">
        <Row label={connected.wallet.name} value={<Address value={connected.account.address} />} />
        {vault !== null && <Row label="Vector wallet" value={<Address value={vault} />} />}
      </Rows>
      <div className="flex flex-wrap gap-xs">
        <Button size="sm" variant="secondary" onClick={() => connectedWallet.set(null)}>
          Disconnect
        </Button>
        <Button
          size="sm"
          variant="secondary"
          disabled={derivation.state === "signing"}
          onClick={() => derive(connected, setDerivation)}
        >
          Derive private keys
        </Button>
      </div>
      <DerivationResult derivation={derivation} />
    </>
  );
}

function DerivationResult({ derivation }: { derivation: Derivation }) {
  switch (derivation.state) {
    case "idle":
      return null;
    case "signing":
      return <Pending>Waiting for the wallet to sign…</Pending>;
    case "done":
      return derivation.valid ? (
        <Notice tone="success">
          The wallet signed the exact derivation bytes. Its private keys derive from them.
        </Notice>
      ) : (
        <Notice tone="danger">The wallet signed other bytes, so no key derives from it.</Notice>
      );
    case "failed":
      return <Notice tone="danger">{derivation.message}</Notice>;
  }
}

async function derive(connected: Connected, update: (derivation: Derivation) => void) {
  update({ state: "signing" });

  try {
    const message = derivationMessage(connected.account.publicKey);
    const { signature } = await signMessage(connected, message);

    update({
      state: "done",
      valid: await verifySignature(connected.account.publicKey, message, signature),
    });
  } catch (error) {
    update({ state: "failed", message: errorMessage(error) });
  }
}
