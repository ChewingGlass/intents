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
import { useEffect, useRef, useState } from "react";
import { bunkerMode } from "@/bunker";
import { BunkerSettings } from "@/components/BunkerSettings";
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
    if (owner !== null && mints.length > 0)
      fundWallet(owner, mints).catch((error: unknown) => onFailure(String(error)));
  }, [owner, mintsKey, onFailure]);
}

function useWalletDropdown() {
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;

    const closeOnOutsideClick = (event: MouseEvent) => {
      if (event.target instanceof Node && !menu.current?.contains(event.target)) setOpen(false);
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };

    document.addEventListener("mousedown", closeOnOutsideClick);
    document.addEventListener("keydown", closeOnEscape);

    return () => {
      document.removeEventListener("mousedown", closeOnOutsideClick);
      document.removeEventListener("keydown", closeOnEscape);
    };
  }, [open]);

  return { menu, open, setOpen };
}

/// The header's wallet menu: each wallet that registers through the Wallet Standard, a test key, and
/// Bunker mode. In Bunker mode the wallet signs the text of each intent, and its Vector wallet's
/// system wallet holds the funds. Otherwise it signs transactions from its own account. The surfnet funds both with
/// cheatcodes as soon as the wallet connects, so the wallet signs with a key that holds nothing on
/// mainnet.
export function WalletMenu() {
  const { menu, open, setOpen } = useWalletDropdown();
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
    <div className="wallet-menu" ref={menu}>
      <button
        type="button"
        className={connected === null ? "btn btn-pri" : "wallet-chip"}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        title={
          connected === null
            ? undefined
            : `${connected.wallet.name}${mode ? " bunker" : ""}, ${funded ? "funded" : "funding"} on the surfnet`
        }
      >
        {connected === null ? (
          "Connect wallet"
        ) : (
          <>
            <strong>me</strong>
            <code>{spender === null ? "…" : shortAddress(spender)}</code>
          </>
        )}
        {mode && <span className="badge badge-gray">bunker</span>}
        <span className="wallet-caret" aria-hidden="true">
          ▾
        </span>
      </button>

      {open && (
        <div className="wallet-dropdown">
          {connected === null ? (
            <WalletChoices onConnect={connectWith} />
          ) : (
            <ConnectedWallet
              connected={connected}
              vault={mode ? (vector?.systemWallet ?? null) : null}
            />
          )}
          {failure !== null && <div className="callout callout-red error-text">{failure}</div>}
          {bunker.error !== null && (
            <div className="callout callout-red error-text">{errorMessage(bunker.error)}</div>
          )}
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
          {mode && connected !== null && vector !== null && <BunkerSettings key={vector.address} />}
        </div>
      )}
    </div>
  );
}

/// Each wallet that registers, then the test key, which the page holds itself.
function WalletChoices(props: { onConnect: (load: () => Promise<StandardWallet>) => void }) {
  const [wallets, setWallets] = useState<StandardWallet[]>([]);

  useEffect(() => watchWallets(setWallets), []);

  return (
    <div className="wallet-choices">
      {wallets.map((wallet) => (
        <button
          type="button"
          key={wallet.name}
          className="wallet-choice"
          onClick={() => props.onConnect(async () => wallet)}
        >
          <img src={wallet.icon} alt="" width={24} height={24} />
          {wallet.name}
        </button>
      ))}
      {wallets.length === 0 && (
        <div className="section-sub">
          No wallet extension registered. A wallet extension shows the text of each intent as it
          signs.
        </div>
      )}
      <button
        type="button"
        className="wallet-choice"
        onClick={() => props.onConnect(createTestWallet)}
      >
        <span className="wallet-choice-icon" aria-hidden="true">
          ⚿
        </span>
        Test key
      </button>
    </div>
  );
}

function ConnectedWallet({ connected, vault }: { connected: Connected; vault: string | null }) {
  const [derivation, setDerivation] = useState<Derivation>({ state: "idle" });

  return (
    <>
      {isTestWallet(connected.wallet) && (
        <div className="callout callout-amber">
          Test key: the page holds this key and signs with no prompt. Install a wallet extension and
          reload to see the text in a real wallet.
        </div>
      )}
      <div className="data-rows">
        <div className="data-row">
          <span className="dr-label">{connected.wallet.name}</span>
          <span className="dr-value long-value">
            <code>{connected.account.address}</code>
          </span>
        </div>
        {vault !== null && (
          <div className="data-row">
            <span className="dr-label">Vector wallet</span>
            <span className="dr-value long-value">
              <code>{vault}</code>
            </span>
          </div>
        )}
      </div>
      <div className="wallet-actions">
        <button type="button" className="btn btn-sec-sm" onClick={() => connectedWallet.set(null)}>
          Disconnect
        </button>
        <button
          type="button"
          className="btn btn-sec-sm"
          disabled={derivation.state === "signing"}
          onClick={() => derive(connected, setDerivation)}
        >
          Derive private keys
        </button>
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
      return <div className="section-sub">Waiting for the wallet to sign…</div>;
    case "done":
      return derivation.valid ? (
        <div className="callout">
          The wallet signed the exact derivation bytes. Its private keys derive from them.
        </div>
      ) : (
        <div className="callout callout-red">
          The wallet signed other bytes, so no key derives from it.
        </div>
      );
    case "failed":
      return <div className="callout callout-red error-text">{derivation.message}</div>;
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
