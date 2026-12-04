import { RiCheckLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Drawer } from "@solana/ui/drawer";
import { Tabs } from "@solana/ui/tabs";
import { Timeline } from "@solana/ui/timeline";
import { short } from "./addresses";

import {
  type Action,
  BUNKER_PROGRAM,
  CORE_MAX_FEE,
  coinOf,
  collectibleAddress,
  contact,
  metadataUri,
  REGISTRY_PROGRAM,
  registryEntry,
  type Slots,
  stakeOf,
  type WalletState,
} from "./data";
import { reserveFor, stakeTargetOf } from "./positions";
import { providerOf } from "./providers";
import { minTokensForSol, newCoin } from "./pump";
import { guarantees, termsOf } from "./texts";
import { poolFor } from "./tokens";

/// SOL, where an interface takes a mint. The System program stands for it.
const SYSTEM_PROGRAM = "11111111111111111111111111111111";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  action: Action;
  slots: Slots;
  wallet: WalletState;
  nonce: number;
}

const API = "https://api.chewing.glass";

function addressOf(name: string, wallet: WalletState): string {
  return contact(name, wallet)?.address ?? name;
}

/// The inputs of the actions that trade or put tokens to work.
function tradeInputsOf(action: Action, slots: Slots, wallet: WalletState): Record<string, string> {
  const target = stakeTargetOf(wallet.validators, slots.stakeWith);
  const reserve = reserveFor(slots.token)?.reserve ?? "";
  const mint = (symbol: string) =>
    symbol === "SOL" ? SYSTEM_PROGRAM : (coinOf(wallet, symbol)?.mint ?? symbol);
  const minOut = () => termsOf(action, slots, wallet)?.receive.split(" ")[0] ?? "";

  switch (action.id) {
    case "swap":
      return providerOf(action, slots, wallet)?.id === "orca"
        ? {
            owner: wallet.vault,
            sell: mint(slots.token),
            buy: mint(slots.toToken),
            amount: slots.amount,
            minOut: minOut(),
            pool: poolFor(slots.token, slots.toToken)?.address ?? "",
          }
        : {
            owner: wallet.vault,
            sell: mint(slots.token),
            buy: mint(slots.toToken),
            amount: slots.amount,
            minOut: minOut(),
          };
    case "stake":
      return target?.kind === "pool"
        ? { owner: wallet.vault, pool: target.address, amount: slots.amount, minOut: minOut() }
        : { owner: wallet.vault, validator: target?.vote ?? "", amount: slots.amount };
    case "deposit":
      return {
        owner: wallet.vault,
        vault: reserve,
        asset: slots.token,
        amount: slots.amount,
        minShares: minOut(),
      };
    case "withdraw":
      return {
        owner: wallet.vault,
        vault: reserve,
        asset: slots.token,
        shares: termsOf(action, slots, wallet)?.spend.split(" ")[0] ?? "",
        minAmount: slots.amount,
      };
    case "launch": {
      const coin = newCoin(slots.name, slots.symbol);
      const minTokens = String(
        Math.floor(minTokensForSol(coin, Number.parseFloat(slots.amount || "0")) * 1e6)
      );
      return {
        creator: wallet.vault,
        mint: coin.mint,
        name: slots.name,
        symbol: slots.symbol,
        uri: metadataUri("coins", slots.symbol),
        quote: SYSTEM_PROGRAM,
        amount: slots.amount,
        minTokens,
      };
    }
    default:
      return {
        owner: wallet.vault,
        asset: collectibleAddress(wallet, slots.name),
        name: slots.name,
        uri: metadataUri("collectibles", slots.name),
        maxPrice: String(CORE_MAX_FEE),
      };
  }
}

/// The inputs as the interface names them. The mock maps its slots by hand.
function inputsOf(action: Action, slots: Slots, wallet: WalletState): Record<string, string> {
  switch (action.id) {
    case "swap":
    case "stake":
    case "deposit":
    case "withdraw":
    case "launch":
    case "mint":
      return tradeInputsOf(action, slots, wallet);
    case "send":
      return {
        from: wallet.vault,
        to: addressOf(slots.recipient, wallet),
        mint: slots.token,
        amount: slots.amount,
      };
    case "unstake":
      return { owner: wallet.vault, stakeAccount: stakeOf(wallet, slots)?.account ?? "" };
    case "propose":
      return {
        multisig: addressOf(slots.multisig, wallet),
        transaction: `token.transfer of ${slots.amount} ${slots.token}`,
      };
    case "approve":
    case "execute":
      return { multisig: addressOf(slots.multisig, wallet), index: slots.proposal };
    case "addMember":
      return {
        multisig: addressOf(slots.multisig, wallet),
        member: addressOf(slots.recipient, wallet),
      };
    case "contact":
      return { address: addressOf(slots.recipient, wallet), label: slots.label };
  }
}

function requestOf(action: Action, slots: Slots, wallet: WalletState) {
  const entry = registryEntry(action, slots, wallet);
  return {
    spec: "sdp-intents@1.0",
    kind: "plan",
    cluster: "devnet",
    wallet: { type: "bunker", owner: "7Ytq…k3Fz" },
    payers: { fee: wallet.feePayer },
    intents: [
      {
        interface: entry.interface,
        implementation: entry.implementation,
        inputs: inputsOf(action, slots, wallet),
      },
    ],
  };
}

const CALLS = [
  {
    title: "Plan",
    description:
      "POST /v1/intents. The service reads the registry, builds the instructions, and simulates them.",
  },
  {
    title: "Text",
    description:
      "The service answers with the text to sign. It renders the same bytes as the bunker program.",
  },
  {
    title: "Sign",
    description: "Phantom signs the text with signMessage. It never sees a transaction.",
  },
  {
    title: "Transaction",
    description:
      "POST /v1/intents/continue with the signature. The transaction carries it in an Ed25519 instruction.",
  },
  { title: "Send", description: "This browser signs as fee payer and sends to devnet." },
  { title: "Landed", description: "POST /v1/landed reads what each intent reported onchain." },
];

export function HowItWorks(props: Props) {
  const request = JSON.stringify(requestOf(props.action, props.slots, props.wallet), null, 2);

  return (
    <Drawer.Root open={props.open} onOpenChange={props.onOpenChange} swipeDirection="right">
      <Drawer.Portal>
        <Drawer.Backdrop />
        <Drawer.Viewport>
          <Drawer.Popup>
            <Drawer.Content>
              <Drawer.Header>
                <Drawer.Title>How this works</Drawer.Title>
                <Drawer.Description>
                  {registryEntry(props.action, props.slots, props.wallet).interface}
                </Drawer.Description>
              </Drawer.Header>
              <Tabs.Root defaultValue="flow">
                <Tabs.List>
                  <Tabs.Tab value="flow">Flow</Tabs.Tab>
                  <Tabs.Tab value="onchain">Onchain</Tabs.Tab>
                  <Tabs.Tab value="request">Request</Tabs.Tab>
                  <Tabs.Tab value="curl">curl</Tabs.Tab>
                  <Tabs.Indicator />
                </Tabs.List>
                <Tabs.Panel value="flow" className="pt-md">
                  <Timeline.Root line aria-label="Calls">
                    {CALLS.map((call) => (
                      <Timeline.Item key={call.title}>
                        <Timeline.Indicator />
                        <Timeline.Content>
                          <Timeline.Title>{call.title}</Timeline.Title>
                          <Timeline.Description>{call.description}</Timeline.Description>
                        </Timeline.Content>
                      </Timeline.Item>
                    ))}
                  </Timeline.Root>
                </Tabs.Panel>
                <Tabs.Panel value="onchain" className="flex flex-col gap-md pt-md">
                  <Onchain
                    action={props.action}
                    slots={props.slots}
                    wallet={props.wallet}
                    nonce={props.nonce}
                  />
                </Tabs.Panel>
                <Tabs.Panel value="request" className="pt-md">
                  <Code text={request} />
                </Tabs.Panel>
                <Tabs.Panel value="curl" className="pt-md">
                  <Code
                    text={`curl -X POST ${API}/v1/intents \\\n  -H 'content-type: application/json' \\\n  -d '${request}'`}
                  />
                </Tabs.Panel>
              </Tabs.Root>
              <Drawer.Close render={<Button variant="secondary" className="self-start" />}>
                Close
              </Drawer.Close>
            </Drawer.Content>
          </Drawer.Popup>
        </Drawer.Viewport>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

function Onchain(props: { action: Action; slots: Slots; wallet: WalletState; nonce: number }) {
  const checks = [
    `The bunker ${short(BUNKER_PROGRAM)} checks Phantom's signature over the text, and nonce ${props.nonce}.`,
    `The registry ${short(REGISTRY_PROGRAM)} rebuilds ${registryEntry(props.action, props.slots, props.wallet).implementation} from its document and matches it to the text.`,
    "Your vault signs the instructions. No key signs for it.",
    "Lighthouse assertions check what changed, after the instructions run.",
  ];

  return (
    <>
      <ol className="flex flex-col gap-xs">
        {checks.map((check) => (
          <li key={check} className="type-body-sm text-strong">
            {check}
          </li>
        ))}
      </ol>
      <div className="flex flex-col gap-2xs">
        <span className="type-body-xs-strong text-subtle">The interface guarantees</span>
        {guarantees(props.action, props.slots, props.wallet).map((guarantee) => (
          <span key={guarantee} className="flex items-start gap-xs type-body-sm text-strong">
            <RiCheckLine className="size-icon-sm shrink-0 text-success" aria-hidden />
            <span className="cap-trim">{guarantee}</span>
          </span>
        ))}
      </div>
    </>
  );
}

function Code({ text }: { text: string }) {
  return (
    <pre className="overflow-x-auto rounded-item bg-emphasized px-md py-sm type-mono-sm text-strong">
      {text}
    </pre>
  );
}
