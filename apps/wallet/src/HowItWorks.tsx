import { RiCheckLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Drawer } from "@solana/ui/drawer";
import { Tabs } from "@solana/ui/tabs";
import { Timeline } from "@solana/ui/timeline";
import { CLUSTER, SERVICE_URL } from "@/devnet/config";
import { short } from "./addresses";
import { type Action, BUNKER_PROGRAM, REGISTRY_PROGRAM, type WalletState } from "./data";
import type { Preview } from "./Flow";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  action: Action;
  wallet: WalletState;
  preview: Preview;
}

type Ready = Extract<Preview, { kind: "ready" }>;

/// The request that the page sent for the preview, as the service received it.
function requestOf(ready: Ready, wallet: WalletState) {
  return {
    wallet: { type: "bunker", address: wallet.vault, lane: ready.planned.text.bunker.lane },
    spec: "sdp-intents@1.0",
    kind: "plan",
    cluster: CLUSTER,
    payers: { fee: wallet.feePayer },
    intents: [ready.planned.intent],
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
    description: "The wallet signs the text with signMessage. It never sees a transaction.",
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
  const ready = props.preview.kind === "ready" ? props.preview : null;
  const request = ready === null ? null : JSON.stringify(requestOf(ready, props.wallet), null, 2);
  const unplanned = "Finish the sentence, and the request that the page sends shows here.";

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
                  {ready?.planned.intent.interface ?? props.action.interface}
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
                  {ready === null ? (
                    <p className="type-body-sm text-subtle">{unplanned}</p>
                  ) : (
                    <Onchain ready={ready} />
                  )}
                </Tabs.Panel>
                <Tabs.Panel value="request" className="pt-md">
                  <Code text={request ?? unplanned} />
                </Tabs.Panel>
                <Tabs.Panel value="curl" className="pt-md">
                  <Code
                    text={
                      request === null
                        ? unplanned
                        : `curl -X POST ${SERVICE_URL}/v1/intents \\\n  -H 'content-type: application/json' \\\n  -d '${request}'`
                    }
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

function Onchain(props: { ready: Ready }) {
  const checks = [
    `The bunker ${short(BUNKER_PROGRAM)} checks the owner's signature over the text, and that lane ${props.ready.planned.text.bunker.lane} is still at the text's nonce.`,
    `The registry ${short(REGISTRY_PROGRAM)} rebuilds ${props.ready.planned.intent.implementation} from its document and matches it to the text.`,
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
        <span className="type-body-xs-strong text-subtle">The guarantees</span>
        {props.ready.guarantees.map((guarantee) => (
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
