import { short } from "@intents/command/model/addresses";
import {
  RiAddLine,
  RiBookOpenFill,
  RiBookOpenLine,
  RiContactsBook3Fill,
  RiContactsBook3Line,
  RiExternalLinkLine,
  RiFilter3Fill,
  RiFilter3Line,
  RiForbidLine,
  RiKey2Fill,
  RiKey2Line,
  RiLogoutBoxRLine,
  RiShieldKeyholeFill,
  RiShieldKeyholeLine,
  RiTeamFill,
  RiTeamLine,
  RiWallet3Fill,
  RiWallet3Line,
} from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { icon } from "@solana/ui/icon";
import { Menu } from "@solana/ui/menu";
import { Sidebar } from "@solana/ui/sidebar";
import { createContext, type ReactNode, useContext, useState } from "react";
import { REGISTRY_URL } from "@/devnet/config";
import { followedRow } from "@/devnet/followed-multisigs";
import { waitsOnVault } from "@/model/votes";
import { ACTION_SOURCES_HASH } from "./action-sources";

import type { MultisigAccount, WalletState } from "./data";
import { RowActions, type RowCommands } from "./RowActions";

const BrandIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);
const WalletIcon = icon(RiWallet3Line, RiWallet3Fill);
const ContactsIcon = icon(RiContactsBook3Line, RiContactsBook3Fill);
const TeamIcon = icon(RiTeamLine, RiTeamFill);
const ScopeIcon = icon(RiFilter3Line, RiFilter3Fill);
const KeyIcon = icon(RiKey2Line, RiKey2Fill);
const RegistryIcon = icon(RiBookOpenLine, RiBookOpenFill);

export type Route =
  | { page: "wallet" }
  | { page: "contacts" }
  | { page: "scope" }
  | { page: "rotation" }
  | { page: "wallets" }
  | { page: "join" }
  | { page: "multisig"; address: string }
  | { page: "batch"; address: string; index: string };

export function hashOf(route: Route): string {
  switch (route.page) {
    case "multisig":
      return `#ms-${encodeURIComponent(route.address)}`;
    case "batch":
      return `#ms-${encodeURIComponent(route.address)}/batch/${encodeURIComponent(route.index)}`;
    default:
      return `#${route.page}`;
  }
}

const BATCH_HASH = /^#ms-([^/]+)\/batch\/(\d+)$/;

/// The page that the hash of a removed page or of a section opens.
const SCOPE_HASHES = ["#organizations", ACTION_SOURCES_HASH];

export function routeOf(hash: string): Route | null {
  if (SCOPE_HASHES.includes(hash)) return { page: "scope" };

  const [, address, index] = BATCH_HASH.exec(hash) ?? [];
  if (address !== undefined && index !== undefined)
    return { page: "batch", address: decodeURIComponent(address), index };

  if (hash.startsWith("#ms-"))
    return { page: "multisig", address: decodeURIComponent(hash.slice(4)) };

  if (
    hash === "#wallet" ||
    hash === "#contacts" ||
    hash === "#scope" ||
    hash === "#rotation" ||
    hash === "#wallets" ||
    hash === "#join"
  )
    return { page: hash.slice(1) } as Route;
  return null;
}

export function waitingOnYou(multisig: MultisigAccount, vault: string): number {
  return multisig.proposals.filter((proposal) => waitsOnVault(proposal, multisig, vault)).length;
}

interface SidebarProps {
  route: Route;
  wallet: WalletState;
  /** The commands of the vault's own page, which a multisig's entry starts. */
  commands: RowCommands;
  /** The bunker switcher, which heads the bunker's own pages. */
  switcher: ReactNode;
  /// Cancels every text that the owner signed and that has not run.
  onCancelTexts: () => void;
  onDisconnect: () => void;
}

/// Below `xl` the page column is narrow beside the composer, so the sidebar starts as its rail.
const startsCollapsed = () => !matchMedia("(min-width: 1280px)").matches;

const sameRoute = (one: Route, other: Route) => hashOf(one) === hashOf(other);

export function AppSidebar(props: SidebarProps) {
  const [collapsed, setCollapsed] = useState(startsCollapsed);

  return (
    <div className="sticky top-0 h-dvh shrink-0">
      <Sidebar.Root aria-label="Main" collapsed={collapsed} onCollapsedChange={setCollapsed}>
        <Sidebar.Header>
          {props.switcher}
          <Sidebar.Trigger />
        </Sidebar.Header>
        <div className="flex flex-wrap items-center gap-xs px-sm type-body-xs text-subtle group-data-collapsed/sidebar:invisible">
          <Address value={props.wallet.vault} size="xs" />
          <Badge size="sm" tone="warning">
            Devnet
          </Badge>
        </div>

        <VaultLinks route={props.route} />
        <MultisigLinks {...props} />

        <Sidebar.Footer>
          <Sidebar.Group>
            <Sidebar.Item href={REGISTRY_URL} target="_blank" rel="noreferrer">
              <RegistryIcon />
              Registry
              <RiExternalLinkLine aria-label="Opens in a new tab" className="ms-auto text-subtle" />
            </Sidebar.Item>
            <AccountMenu {...props} />
          </Sidebar.Group>
        </Sidebar.Footer>
      </Sidebar.Root>
    </div>
  );
}

/// The pages of the bunker in use, under its switcher.
function VaultLinks(props: Pick<SidebarProps, "route">) {
  const is = (route: Route) => sameRoute(route, props.route);

  return (
    <Sidebar.Group>
      <Sidebar.Item href="#wallet" selected={is({ page: "wallet" })}>
        <WalletIcon />
        Overview
      </Sidebar.Item>
      <Sidebar.Item href="#contacts" selected={is({ page: "contacts" })}>
        <ContactsIcon />
        Contacts
      </Sidebar.Item>
      <Sidebar.Item href="#scope" selected={is({ page: "scope" })}>
        <ScopeIcon />
        Scope
      </Sidebar.Item>
      <Sidebar.Item href="#rotation" selected={is({ page: "rotation" })}>
        <KeyIcon />
        Owner key
      </Sidebar.Item>
    </Sidebar.Group>
  );
}

/// The followed multisigs, each with the proposals that wait on the vault, and the page that adds one.
function MultisigLinks(props: SidebarProps) {
  const { route } = props;
  const shown = route.page === "batch" || route.page === "multisig" ? route.address : null;

  return (
    <Sidebar.Group>
      <Sidebar.GroupLabel>
        Multisigs
        <Sidebar.GroupAction aria-label="Create or add a multisig" render={<a href="#join" />}>
          <RiAddLine />
        </Sidebar.GroupAction>
      </Sidebar.GroupLabel>
      {props.wallet.multisigs.map((multisig) => (
        <div key={multisig.address} className="flex items-center">
          <Sidebar.Item
            className="min-w-0 flex-1"
            href={hashOf({ page: "multisig", address: multisig.address })}
            selected={shown === multisig.address}
            data-label={multisig.name}
          >
            <TeamIcon />
            {multisig.name}
            {waitingOnYou(multisig, props.wallet.vault) > 0 && (
              <Badge size="sm">{waitingOnYou(multisig, props.wallet.vault)}</Badge>
            )}
          </Sidebar.Item>
          <div className="group-data-collapsed/sidebar:hidden">
            <RowActions row={followedRow(multisig)} commands={props.commands} hintLabel={false} />
          </div>
        </div>
      ))}
      {props.wallet.multisigs.length === 0 && (
        <Sidebar.Item href="#join" selected={route.page === "join"}>
          <RiAddLine />
          Create or add one
        </Sidebar.Item>
      )}
    </Sidebar.Group>
  );
}

function AccountMenu(props: SidebarProps) {
  return (
    <Menu.Root>
      <Sidebar.Item render={<Menu.Trigger />}>
        <Avatar.Root color="violet">
          <Avatar.Fallback>{props.wallet.ownerWallet.slice(0, 1)}</Avatar.Fallback>
        </Avatar.Root>
        {props.wallet.ownerWallet} · {short(props.wallet.owner)}
      </Sidebar.Item>
      <Menu.Portal>
        <Menu.Positioner side="top" align="start">
          <Menu.Popup>
            <Menu.Item onClick={props.onCancelTexts}>
              <RiForbidLine aria-hidden />
              Cancel unsent messages
            </Menu.Item>
            <Menu.Separator />
            <Menu.Item onClick={props.onDisconnect}>
              <RiLogoutBoxRLine aria-hidden />
              Disconnect
            </Menu.Item>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

/// The bar across the top of a narrow screen. The bottom bar holds the pages.
export function PhoneTopBar() {
  return (
    <header className="flex items-center gap-xs px-[max(16px,env(safe-area-inset-left,0px))] pt-[max(var(--padding-sm),env(safe-area-inset-top,0px))] pb-xs">
      <Avatar.Root shape="square" size="sm" className="bg-brand text-on-brand">
        <BrandIcon aria-hidden />
      </Avatar.Root>
      <span className="type-body-md-strong text-strong">Bunker</span>
      <Badge size="sm" tone="warning">
        Devnet
      </Badge>
    </header>
  );
}

/// The name of the bunker in use, which the heading of each of its pages shows.
export const BunkerNameContext = createContext<string | null>(null);

/// The frame every page shares: its title, a line under it, actions at the end, then the content.
/// `ofBunker` names the bunker in use above the title, for a page whose change applies to it only.
export function Page(props: {
  title: string;
  ofBunker?: boolean;
  description?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  const bunker = useContext(BunkerNameContext);

  return (
    <div className="flex w-full max-w-lg flex-col gap-(--layout-app-section-gap)">
      <header className="flex flex-wrap items-end justify-between gap-md">
        <div className="flex min-w-0 flex-col gap-2xs">
          {props.ofBunker === true && bunker !== null && (
            <p className="type-body-xs-strong text-subtle">{bunker}</p>
          )}
          <h1 className="type-heading-xl text-strong">{props.title}</h1>
          {props.description !== undefined && (
            <div className="type-body-sm text-subtle">{props.description}</div>
          )}
        </div>
        {props.actions}
      </header>
      {props.children}
    </div>
  );
}
