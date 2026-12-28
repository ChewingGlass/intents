// The pages of a narrow screen, in a bar fixed to the bottom. Act in its centre opens the composer
// from any page.

import {
  RiContactsBook3Fill,
  RiContactsBook3Line,
  RiFilter3Fill,
  RiFilter3Line,
  RiFlashlightFill,
  RiHome5Fill,
  RiHome5Line,
  RiMenuLine,
} from "@remixicon/react";
import { icon } from "@solana/ui/icon";
import type { ReactNode } from "react";

import { MoreSheet, type MoreSheetProps } from "./MoreSheet";
import { hashOf, type Route } from "./Shell";

const HomeIcon = icon(RiHome5Line, RiHome5Fill);
const ContactsIcon = icon(RiContactsBook3Line, RiContactsBook3Fill);
const ScopeIcon = icon(RiFilter3Line, RiFilter3Fill);

const TARGET =
  "flex min-h-12 min-w-0 flex-1 flex-col items-center justify-center gap-3xs rounded-item type-body-xs text-subtle outline-none focus-visible:focus-ring aria-[current=page]:text-strong data-current:text-strong";

function PageLink(props: { href: string; current: boolean; label: string; icon: ReactNode }) {
  return (
    <a href={props.href} aria-current={props.current ? "page" : undefined} className={TARGET}>
      {props.icon}
      {props.label}
    </a>
  );
}

/// The pages that More holds, so More reads as the page in use when one of them shows.
const MORE_PAGES: ReadonlySet<Route["page"]> = new Set([
  "rotation",
  "wallets",
  "join",
  "multisig",
  "batch",
]);

export function BottomNav(props: { route: Route; onAct: () => void; more: MoreSheetProps }) {
  const { page } = props.route;

  return (
    <nav
      aria-label="Main"
      className="fixed inset-x-0 bottom-0 z-30 flex h-(--layout-bottom-nav-h) items-start gap-2xs border-t border-separator bg-page px-xs pt-xs pb-[env(safe-area-inset-bottom,0px)]"
    >
      <PageLink
        href="#wallet"
        current={page === "wallet"}
        label="Home"
        icon={<HomeIcon aria-hidden />}
      />
      <PageLink
        href="#contacts"
        current={page === "contacts"}
        label="Contacts"
        icon={<ContactsIcon aria-hidden />}
      />
      <button type="button" className={TARGET} onClick={props.onAct}>
        <span className="flex size-10 items-center justify-center rounded-full bg-brand text-on-brand shadow-elevation-2">
          <RiFlashlightFill aria-hidden className="size-icon-md" />
        </span>
        <span className="type-body-xs-strong text-strong">Act</span>
      </button>
      <PageLink
        href="#scope"
        current={page === "scope"}
        label="Scope"
        icon={<ScopeIcon aria-hidden />}
      />
      <MoreSheet
        key={hashOf(props.route)}
        {...props.more}
        trigger={
          <button
            type="button"
            className={TARGET}
            data-current={MORE_PAGES.has(page) ? "" : undefined}
          >
            <RiMenuLine aria-hidden />
            More
          </button>
        }
      />
    </nav>
  );
}
