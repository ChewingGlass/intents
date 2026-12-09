import { RiShieldKeyholeFill, RiShieldKeyholeLine } from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Button } from "@solana/ui/button";
import { icon } from "@solana/ui/icon";

import { Bunker, BunkerDetails } from "./Bunker";
import { Call } from "./Call";
import { Hero } from "./Hero";
import { Model } from "./Model";
import { Problems } from "./Problems";
import { Section } from "./Section";
import { Transaction } from "./Transaction";

const BunkerIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

const WALLET = "/";

const WHY = [
  "People read what they approve, so fewer wallets are drained by blind signing.",
  "A hacked server cannot trick a signer. The chain checks.",
  "A protocol integrates once, and every wallet and agent gets it.",
  "AI agents get a safe, typed catalogue of what they can do.",
];

function OpenWallet(props: { size: "md" | "lg" }) {
  return (
    <Button size={props.size} render={<a href={WALLET} />} nativeButton={false}>
      Open the wallet
    </Button>
  );
}

function Why() {
  return (
    <Section id="why" title="Why it matters">
      <ul className="grid grid-cols-1 gap-x-2xl gap-y-md sm:grid-cols-2">
        {WHY.map((line) => (
          <li key={line} className="border-brand border-s-2 ps-md type-body-lg text-strong">
            {line}
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap items-center gap-md">
        <OpenWallet size="lg" />
        <p className="type-body-sm text-subtle">A devnet demo of unaudited programs.</p>
      </div>
    </Section>
  );
}

export function Primer() {
  return (
    <div className="primer mx-auto flex min-h-dvh w-full max-w-(--container-md) flex-col gap-3xl py-2xl">
      <nav aria-label="Bunker" className="flex items-center justify-between gap-md">
        <a href={WALLET} className="flex items-center gap-xs">
          <Avatar.Root shape="square" size="md" className="bg-brand text-on-brand">
            <BunkerIcon aria-hidden />
          </Avatar.Root>
          <span className="type-body-md-strong text-strong">Bunker</span>
        </a>
        <OpenWallet size="md" />
      </nav>
      <main className="flex flex-col gap-(--gap-5xl)">
        <Hero />
        <Problems />
        <Model />
        <Call />
        <Transaction />
        <Bunker />
        <BunkerDetails />
        <Why />
      </main>
    </div>
  );
}
