import { short } from "@intents/command/model/addresses";
import {
  RiAccountCircleLine,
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
  RiTeamFill,
  RiTeamLine,
  RiWallet3Fill,
  RiWallet3Line,
} from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { icon } from "@solana/ui/icon";
import { Menu } from "@solana/ui/menu";
import { Sidebar } from "@solana/ui/sidebar";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";
import { REGISTRY_URL } from "@/devnet/config";
import { followedRow } from "@/devnet/followed-multisigs";
import { InfoHint } from "@/InfoHint";
import { waitsOnVault } from "@/model/votes";

import type { MultisigAccount, WalletState } from "./data";
import { RowActions, type RowCommands } from "./RowActions";

const WalletIcon = icon(RiWallet3Line, RiWallet3Fill);
const LabelsIcon = icon(RiContactsBook3Line, RiContactsBook3Fill);
const TeamIcon = icon(RiTeamLine, RiTeamFill);
const ScopeIcon = icon(RiFilter3Line, RiFilter3Fill);
const KeyIcon = icon(RiKey2Line, RiKey2Fill);
const RegistryIcon = icon(RiBookOpenLine, RiBookOpenFill);

export type Route =
  | { page: "wallet" }
  | { page: "labels" }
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
const SCOPE_HASHES = ["#organizations", "#action-sources"];
const LABELS_HASHES = ["#contacts"];

export function routeOf(hash: string): Route | null {
  if (SCOPE_HASHES.includes(hash)) return { page: "scope" };
  if (LABELS_HASHES.includes(hash)) return { page: "labels" };

  const [, address, index] = BATCH_HASH.exec(hash) ?? [];
  if (address !== undefined && index !== undefined)
    return { page: "batch", address: decodeURIComponent(address), index };

  if (hash.startsWith("#ms-"))
    return { page: "multisig", address: decodeURIComponent(hash.slice(4)) };

  if (
    hash === "#wallet" ||
    hash === "#labels" ||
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

/// On a phone, the collapsed sidebar is a bar across the top that holds only its trigger, and the
/// open sidebar covers the page. The bar keeps its height while the sidebar is open.
const PHONE_BAR =
  "max-md:z-30 max-md:h-auto max-md:min-h-[calc(3*var(--padding-xs)+var(--size-icon-sm)+2*var(--padding-sm))] max-md:bg-page max-md:shadow-[0_1px_0_var(--border-separator)]";
const PHONE_NAV =
  "max-md:data-collapsed:h-auto max-md:data-collapsed:w-full max-md:data-collapsed:[&>:not(:first-child)]:hidden max-md:not-data-collapsed:fixed max-md:not-data-collapsed:inset-y-0 max-md:not-data-collapsed:start-0 max-md:not-data-collapsed:overflow-y-auto max-md:not-data-collapsed:bg-page max-md:not-data-collapsed:shadow-elevation-3";
const PHONE_HEADER = "max-md:group-data-collapsed/sidebar:[&>:not([data-sidebar-trigger])]:hidden";

const PHONE_QUERY = "(max-width: 767px)";
const onPhone = () => matchMedia(PHONE_QUERY).matches;

/// On a phone the open sidebar covers the page, so it closes when the person picks a page or
/// another bunker, and when the window narrows to a phone's width.
function usePhoneCollapse(shown: string) {
  const [collapsed, setCollapsed] = useState(onPhone);
  const [shownFor, setShownFor] = useState(shown);

  if (shownFor !== shown) {
    setShownFor(shown);
    if (onPhone()) setCollapsed(true);
  }

  useEffect(() => {
    const phone = matchMedia(PHONE_QUERY);
    const onNarrow = () => {
      if (phone.matches) setCollapsed(true);
    };

    phone.addEventListener("change", onNarrow);
    return () => phone.removeEventListener("change", onNarrow);
  }, []);

  return { collapsed, setCollapsed };
}

const sameRoute = (one: Route, other: Route) => hashOf(one) === hashOf(other);

export function AppSidebar(props: SidebarProps) {
  const { collapsed, setCollapsed } = usePhoneCollapse(
    `${hashOf(props.route)} ${props.wallet.vault}`
  );

  return (
    <div className={`sticky top-0 h-dvh shrink-0 ${PHONE_BAR}`}>
      <Sidebar.Root
        aria-label="Main"
        collapsed={collapsed}
        onCollapsedChange={setCollapsed}
        className={PHONE_NAV}
      >
        <Sidebar.Header className={PHONE_HEADER}>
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
      <Sidebar.Item href="#labels" selected={is({ page: "labels" })}>
        <LabelsIcon />
        Labels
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
        <RiAccountCircleLine aria-hidden />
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

/// The name of the bunker in use, which the heading of each of its pages shows.
export const BunkerNameContext = createContext<string | null>(null);

/// The frame every page shares: its title, a line under it, actions at the end, then the content.
/// `ofBunker` names the bunker in use above the title, for a page whose change applies to it only.
/// `info` explains the page behind an icon beside the title.
export function Page(props: {
  title: string;
  ofBunker?: boolean;
  description?: ReactNode;
  info?: string;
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
          <div className="flex items-center gap-xs">
            <h1 className="type-heading-xl text-strong">{props.title}</h1>
            {props.info !== undefined && (
              <InfoHint label={`About: ${props.title}`}>{props.info}</InfoHint>
            )}
          </div>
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
