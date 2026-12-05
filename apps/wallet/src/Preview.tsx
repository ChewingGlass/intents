// The one preview under the box, for every action: the text the owner signs, the guarantees, and
// Sign and Cancel. The command is edited in the box, so the preview holds no form.

import { RiCodeSSlashLine, RiCoinsFill, RiCoinsLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { ChatEvent } from "@solana/ui/chat-event";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { Spinner } from "@solana/ui/spinner";
import { useState } from "react";

import type { Parsed } from "@/command/parse";
import type { WalletState } from "./data";
import type { Flow } from "./Flow";
import { HowItWorks } from "./HowItWorks";
import { SignedText } from "./SignedText";

const CoinsIcon = icon(RiCoinsLine, RiCoinsFill);

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

function Body(props: { flow: Flow; developer: boolean }) {
  const { preview, phase } = props.flow;

  switch (preview.kind) {
    case "incomplete":
      return <p className="type-body-sm text-subtle">Finish the command in the box.</p>;
    case "planning":
      return (
        <span className="flex items-center gap-xs type-body-sm text-subtle">
          <Spinner aria-hidden />
          Asking the registry for the text you sign
        </span>
      );
    case "problem":
    case "failed":
      return <p className="type-body-sm text-subtle">Change the command in the box.</p>;
    case "ready":
      return (
        <SignedText
          planned={preview.planned}
          guarantees={preview.guarantees}
          signed={phase !== "draft"}
          developer={props.developer}
        />
      );
  }
}

export function CommandPreview(props: {
  parsed: Parsed;
  flow: Flow;
  wallet: WalletState;
  developer: boolean;
  onClose: () => void;
}) {
  const [howOpen, setHowOpen] = useState(false);
  const { flow } = props;
  const ready = flow.phase === "draft" && flow.preview.kind === "ready";
  const title =
    flow.preview.kind === "ready"
      ? flow.preview.planned.text.display.join("; ")
      : (props.parsed.action?.phrase.verb ?? "");

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Row className="flex-wrap">
        <Card.Title className="wrap-anywhere">{title}</Card.Title>
        <Button variant="ghost" size="sm" trim="end" onClick={() => setHowOpen(true)}>
          <RiCodeSSlashLine aria-hidden />
          Show how this works
        </Button>
      </Card.Row>

      <Body flow={flow} developer={props.developer} />

      {flow.phase === "draft" && (
        <div className="flex flex-wrap gap-2xs">
          <Button disabled={!ready} focusableWhenDisabled onClick={flow.sign}>
            Sign in {props.wallet.ownerWallet}
          </Button>
          <Button variant="tertiary" onClick={props.onClose}>
            Cancel
          </Button>
        </div>
      )}

      {flow.signature !== undefined && (
        <ChatEvent.Root>
          <CoinsIcon aria-hidden />
          <ChatEvent.Text className="wrap-anywhere">{title}: landed on devnet</ChatEvent.Text>
          <Link href={EXPLORER(flow.signature)}>View on explorer</Link>
        </ChatEvent.Root>
      )}

      <HowItWorks
        open={howOpen}
        onOpenChange={setHowOpen}
        interfaceId={props.parsed.action?.id ?? ""}
        wallet={props.wallet}
        preview={flow.preview}
      />
    </Card.Root>
  );
}
