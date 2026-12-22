import { short } from "@intents/command/model/addresses";
import {
  RiAddLine,
  RiBookOpenFill,
  RiBookOpenLine,
  RiBuilding2Fill,
  RiBuilding2Line,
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
  RiWalletLine,
} from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { icon } from "@solana/ui/icon";
import { Menu } from "@solana/ui/menu";
import { Sidebar } from "@solana/ui/sidebar";
import { type ReactNode, useState } from "react";
import { REGISTRY_URL } from "@/devnet/config";
import { followedRow } from "@/devnet/followed-multisigs";
import { waitsOnVault } from "@/model/votes";

import type { MultisigAccount, WalletState } from "./data";
import { RowActions, type RowCommands } from "./RowActions";

const BrandIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);
const WalletIcon = icon(RiWallet3Line, RiWallet3Fill);
const WalletsIcon = icon(RiWalletLine, RiWallet3Fill);
const ContactsIcon = icon(RiContactsBook3Line, RiContactsBook3Fill);
const TeamIcon = icon(RiTeamLine, RiTeamFill);
const ScopeIcon = icon(RiFilter3Line, RiFilter3Fill);
const KeyIcon = icon(RiKey2Line, RiKey2Fill);
const RegistryIcon = icon(RiBookOpenLine, RiBookOpenFill);
const OrganizationsIcon = icon(RiBuilding2Line, RiBuilding2Fill);

export type Route =
  | { page: "wallet" }
  | { page: "contacts" }
  | { page: "scope" }
  | { page: "rotation" }
  | { page: "wallets" }
  | { page: "organizations" }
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

export function routeOf(hash: string): Route | null {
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
    hash === "#organizations" ||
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
  /** The label of the wallet that acts, and how many wallets the key opens. */
  current: { label: string; wallets: number };
  /// Cancels every text that the owner signed and that has not run.
  onCancelTexts: () => void;
  onDisconnect: () => void;
}

/// On a phone, the collapsed sidebar is a bar across the top that holds only its trigger, and the
/// open sidebar covers the page. The bar keeps its height while the sidebar is open.
const PHONE_BAR =
  "max-md:z-30 max-md:h-auto max-md:min-h-[calc(3*var(--padding-xs)+var(--size-icon-sm)+2*var(--padding-sm))] max-md:bg-page max-md:shadow-[0_1px_0_var(--border-separator)]";
const PHONE_NAV =
  "max-md:data-collapsed:h-auto max-md:data-collapsed:w-full max-md:data-collapsed:[&>:not(:first-child)]:hidden max-md:not-data-collapsed:fixed max-md:not-data-collapsed:inset-y-0 max-md:not-data-collapsed:start-0 max-md:not-data-collapsed:overflow-y-auto max-md:not-data-collapsed:bg-page max-md:not-data-collapsed:shadow-elevation-3";
const PHONE_HEADER = "max-md:group-data-collapsed/sidebar:[&>:not([data-sidebar-trigger])]:hidden";

const onPhone = () => matchMedia("(max-width: 767px)").matches;

/// On a phone the open sidebar covers the page, so it closes when the person picks a page.
function usePhoneCollapse(route: Route) {
  const [collapsed, setCollapsed] = useState(onPhone);
  const [shownFor, setShownFor] = useState(hashOf(route));

  if (shownFor !== hashOf(route)) {
    setShownFor(hashOf(route));
    if (onPhone()) setCollapsed(true);
  }

  return { collapsed, setCollapsed };
}

const sameRoute = (one: Route, other: Route) => hashOf(one) === hashOf(other);

export function AppSidebar(props: SidebarProps) {
  const { collapsed, setCollapsed } = usePhoneCollapse(props.route);

  return (
    <div className={`sticky top-0 h-dvh shrink-0 ${PHONE_BAR}`}>
      <Sidebar.Root
        aria-label="Main"
        collapsed={collapsed}
        onCollapsedChange={setCollapsed}
        className={PHONE_NAV}
      >
        <Sidebar.Header className={PHONE_HEADER}>
          <Sidebar.Item render={<a href="#wallet" />}>
            <Avatar.Root shape="square" className="bg-brand text-on-brand">
              <BrandIcon aria-hidden />
            </Avatar.Root>
            Bunker
            <Badge size="sm" tone="warning">
              Devnet
            </Badge>
          </Sidebar.Item>
          <Sidebar.Trigger />
        </Sidebar.Header>

        <VaultLinks route={props.route} current={props.current} />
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

/// The pages of the vault itself.
function VaultLinks(props: Pick<SidebarProps, "route" | "current">) {
  const is = (route: Route) => sameRoute(route, props.route);

  return (
    <Sidebar.Group>
      <Sidebar.Item href="#wallet" selected={is({ page: "wallet" })}>
        <WalletIcon />
        {props.current.label}
      </Sidebar.Item>
      <Sidebar.Item href="#wallets" selected={is({ page: "wallets" })}>
        <WalletsIcon />
        Bunkers
        <Badge size="sm">{props.current.wallets}</Badge>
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
      <Sidebar.Item href="#organizations" selected={is({ page: "organizations" })}>
        <OrganizationsIcon />
        Organizations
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
              Cancel unsent texts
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

/// The frame every page shares: its title, a line under it, actions at the end, then the content.
export function Page(props: {
  title: string;
  description?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="flex w-full max-w-lg flex-col gap-(--layout-app-section-gap)">
      <header className="flex flex-wrap items-end justify-between gap-md">
        <div className="flex min-w-0 flex-col gap-2xs">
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
