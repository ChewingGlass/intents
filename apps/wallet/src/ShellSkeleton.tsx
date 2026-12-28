// The app's frame while a remembered wallet reconnects and its session starts, so a returning person
// sees the wallet take shape instead of the connect page. The frame matches `AppFrame` on a wide
// screen and the wallet page, and every value is a placeholder.

import { RiShieldKeyholeFill, RiShieldKeyholeLine } from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Card } from "@solana/ui/card";
import { icon } from "@solana/ui/icon";
import { Sidebar } from "@solana/ui/sidebar";
import { Panel } from "@/Panel";

const BrandIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

const NAV_ITEMS = 5;

function Bar(props: { className: string }) {
  return (
    <span
      aria-hidden
      className={`block rounded-item bg-sunken motion-safe:animate-pulse ${props.className}`}
    />
  );
}

export function ShellSkeleton() {
  return (
    <section
      className="flex min-h-dvh max-lg:flex-col"
      aria-busy="true"
      aria-label="Loading your wallet"
    >
      <div className="sticky top-0 h-dvh shrink-0 max-lg:hidden">
        <Sidebar.Root aria-label="Main">
          <Sidebar.Header>
            <Sidebar.Item render={<span />}>
              <Avatar.Root shape="square" className="bg-brand text-on-brand">
                <BrandIcon aria-hidden />
              </Avatar.Root>
              Bunker
              <Badge size="sm" tone="warning">
                Devnet
              </Badge>
            </Sidebar.Item>
          </Sidebar.Header>
          <Sidebar.Group>
            {Array.from({ length: NAV_ITEMS }, (_, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: placeholders of one fixed list.
              <Bar key={index} className="mx-sm my-xs h-4 w-32" />
            ))}
          </Sidebar.Group>
        </Sidebar.Root>
      </div>

      <main className="flex min-w-0 flex-1 flex-col gap-xl pt-[calc(2*var(--padding-xs))] pb-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:pt-xs max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]">
        <div className="flex w-full max-w-lg flex-col gap-(--layout-app-section-gap)">
          <header className="flex flex-col gap-2xs">
            <h1 className="type-heading-xl text-strong">Wallet</h1>
            <Bar className="h-4 w-64" />
          </header>

          <section className="grid grid-cols-1 gap-xs md:grid-cols-3">
            {["Available", "Staked", "Earning"].map((title) => (
              <Panel key={title} size="sm" className="min-w-0">
                <Card.Description>{title}</Card.Description>
                <Bar className="h-7 w-24" />
                <Bar className="h-3 w-32" />
              </Panel>
            ))}
          </section>

          <Bar className="h-40 w-full rounded-card" />
        </div>
      </main>

      <div className="sticky top-0 flex h-dvh w-(--layout-sheet-w) shrink-0 flex-col gap-sm border-s border-separator px-lg py-sm max-lg:hidden">
        <Bar className="h-3 w-32" />
        <Bar className="h-14 w-full rounded-lg" />
      </div>
    </section>
  );
}
