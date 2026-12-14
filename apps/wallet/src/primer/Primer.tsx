import { RiShieldKeyholeFill, RiShieldKeyholeLine } from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Button } from "@solana/ui/button";
import { icon } from "@solana/ui/icon";

import { Call } from "./Call";
import { HowItWorks } from "./HowItWorks";
import { Model } from "./Model";
import { Problems } from "./Problems";
import { Transaction } from "./Transaction";
import { VectorAccount } from "./VectorAccount";

const BrandIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

const WALLET = "/";

function OpenWallet(props: { size: "md" | "lg" }) {
  return (
    <Button size={props.size} render={<a href={WALLET} />} nativeButton={false}>
      Open the wallet
    </Button>
  );
}

function Footer() {
  return (
    <footer className="flex flex-wrap items-center gap-md">
      <OpenWallet size="lg" />
      <p className="type-body-sm text-subtle">A devnet demo of unaudited programs.</p>
    </footer>
  );
}

export function Primer() {
  return (
    <div className="primer mx-auto flex min-h-dvh w-full max-w-(--container-lg) flex-col gap-3xl py-2xl">
      <nav aria-label="Wallet" className="flex items-center justify-between gap-md">
        <a href={WALLET} className="flex items-center gap-xs">
          <Avatar.Root shape="square" size="md" className="bg-brand text-on-brand">
            <BrandIcon aria-hidden />
          </Avatar.Root>
          <span className="type-body-md-strong text-strong">Intents wallet</span>
        </a>
        <OpenWallet size="md" />
      </nav>
      <main className="flex flex-col gap-(--gap-5xl)">
        <div className="flex flex-col gap-3xl">
          <div className="flex flex-col gap-xs">
            <h1 className="type-display-lg text-strong">Read what you sign</h1>
            <p className="type-body-xl text-subtle">
              Clear signing for Solana, and an owner key that can be quantum safe.
            </p>
          </div>
          <Problems />
        </div>
        <HowItWorks />
        <Model />
        <Call />
        <Transaction />
        <VectorAccount />
      </main>
      <Footer />
    </div>
  );
}
