import {
  RiAddLine,
  RiArrowDownSLine,
  RiContactsBook3Line,
  RiForbidLine,
  RiLogoutBoxRLine,
  RiShieldLine,
  RiTeamLine,
  RiWallet3Line,
} from "@remixicon/react";
import { Menu } from "@solana/ui/menu";
import type { ReactNode } from "react";
import { short } from "./addresses";

import type { MultisigAccount, WalletState } from "./data";

export type Route =
  | { page: "wallet" }
  | { page: "contacts" }
  | { page: "join" }
  | { page: "multisig"; name: string };

export function hashOf(route: Route): string {
  return route.page === "multisig" ? `#ms-${encodeURIComponent(route.name)}` : `#${route.page}`;
}

export function routeOf(hash: string): Route | null {
  if (hash.startsWith("#ms-")) return { page: "multisig", name: decodeURIComponent(hash.slice(4)) };
  if (hash === "#wallet" || hash === "#contacts" || hash === "#join")
    return { page: hash.slice(1) } as Route;
  return null;
}

/// Proposals that wait on the person: open ones they have not approved, and ones ready to execute.
export function waitingOnYou(multisig: MultisigAccount, vault: string): number {
  return multisig.proposals.filter(
    (p) => !p.approvals.includes(vault) || p.approvals.length >= multisig.threshold
  ).length;
}

interface HeaderProps {
  route: Route;
  wallet: WalletState;
  developer: boolean;
  onDeveloper: (on: boolean) => void;
  /** The registry organizations whose actions the page offers. */
  organizations: readonly string[];
  onOrganizations: (organizations: readonly string[]) => void;
  /// Cancels every text that the owner signed and that has not run.
  onCancelTexts: () => void;
  onDisconnect: () => void;
}

const go = (route: Route) => {
  location.hash = hashOf(route);
};

const TRIGGER =
  "bk-focus flex min-h-10 cursor-pointer items-center gap-2 rounded-[10px] border border-bk-line bg-bk-surface px-3 text-[14px] text-bk-ink hover:border-bk-ink";

/// The brand, the network, and the two places a person acts from: the vault and a multisig.
export function Header(props: HeaderProps) {
  return (
    <header className="flex flex-wrap items-center justify-between gap-3 border-b border-bk-line bg-bk-surface px-[clamp(16px,4vw,48px)] py-4">
      <a href="#wallet" className="bk-focus flex items-center gap-2.5 text-bk-ink no-underline">
        <span className="flex size-8 items-center justify-center rounded-[9px] bg-bk-ink">
          <RiShieldLine aria-hidden className="size-[18px] text-bk-on-ink" />
        </span>
        <span className="font-bk-display text-[18px] font-bold">Bunker</span>
        <span className="rounded-full bg-bk-warn-tint px-2 py-[3px] text-[12px] font-medium text-bk-warn">
          Devnet
        </span>
      </a>
      <nav aria-label="Accounts" className="flex flex-wrap items-center gap-2">
        <VaultMenu {...props} />
        <MultisigMenu {...props} />
      </nav>
    </header>
  );
}

/// The registry's organizations and any chosen one that it no longer lists.
function listedOrganizations(props: HeaderProps): string[] {
  return [...new Set([...(props.wallet.offered?.organizations ?? []), ...props.organizations])];
}

function VaultMenu(props: HeaderProps) {
  const here = props.route.page === "wallet" || props.route.page === "contacts";

  return (
    <Menu.Root>
      <Menu.Trigger className={TRIGGER} aria-label={`Vault ${props.wallet.vault}`}>
        <span
          className={`size-2 rounded-full ${here ? "bg-bk-brand" : "bg-bk-ghost"}`}
          aria-hidden
        />
        Vault {short(props.wallet.vault)}
        <RiArrowDownSLine aria-hidden className="size-4 text-bk-subtle" />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner side="bottom" align="end">
          <Menu.Popup>
            <Menu.Item onClick={() => go({ page: "wallet" })}>
              <RiWallet3Line aria-hidden />
              Wallet
            </Menu.Item>
            <Menu.Item onClick={() => go({ page: "contacts" })}>
              <RiContactsBook3Line aria-hidden />
              Contacts
            </Menu.Item>
            <Menu.Item onClick={() => void navigator.clipboard.writeText(props.wallet.vault)}>
              Copy the vault address
            </Menu.Item>
            <Menu.Separator />
            <Menu.Group>
              <Menu.GroupLabel>
                {props.wallet.ownerWallet} · {short(props.wallet.owner)}
              </Menu.GroupLabel>
              <Menu.CheckboxItem checked={props.developer} onCheckedChange={props.onDeveloper}>
                <Menu.CheckboxItemIndicator />
                Developer mode
              </Menu.CheckboxItem>
            </Menu.Group>
            <Menu.Separator />
            <Menu.Group>
              <Menu.GroupLabel>Actions from</Menu.GroupLabel>
              {listedOrganizations(props).map((organization) => (
                <Menu.CheckboxItem
                  key={organization}
                  checked={props.organizations.includes(organization)}
                  onCheckedChange={(checked) =>
                    props.onOrganizations(
                      checked
                        ? [...props.organizations, organization]
                        : props.organizations.filter((chosen) => chosen !== organization)
                    )
                  }
                >
                  <Menu.CheckboxItemIndicator />
                  {organization}
                </Menu.CheckboxItem>
              ))}
            </Menu.Group>
            <Menu.Separator />
            <Menu.Item onClick={props.onCancelTexts}>
              <RiForbidLine aria-hidden />
              Cancel unsent texts
            </Menu.Item>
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

/// The multisig shown, or the first one, with how many proposals wait on the person in all of them.
function MultisigMenu(props: HeaderProps) {
  const { multisigs, vault } = props.wallet;
  const current = props.route.page === "multisig" ? props.route.name : null;
  const waiting = multisigs.reduce((total, multisig) => total + waitingOnYou(multisig, vault), 0);

  return (
    <Menu.Root>
      <Menu.Trigger className={TRIGGER} aria-label="Multisigs">
        <RiTeamLine aria-hidden className="size-4" />
        {current ?? multisigs[0]?.name ?? "Multisigs"}
        {waiting > 0 && (
          <span className="rounded-full bg-bk-ink px-[7px] py-px text-[12px] text-bk-on-ink">
            {waiting}
          </span>
        )}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner side="bottom" align="end">
          <Menu.Popup>
            {multisigs.map((multisig) => (
              <Menu.Item
                key={multisig.name}
                onClick={() => go({ page: "multisig", name: multisig.name })}
              >
                <RiTeamLine aria-hidden />
                {multisig.name}
                {waitingOnYou(multisig, vault) > 0 && ` · ${waitingOnYou(multisig, vault)} waiting`}
              </Menu.Item>
            ))}
            {multisigs.length > 0 && <Menu.Separator />}
            <Menu.Item onClick={() => go({ page: "join" })}>
              <RiAddLine aria-hidden />
              Create or add a multisig
            </Menu.Item>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

/// The frame of every page but the wallet's: its title, a line under it, then the content.
export function Page(props: { title: string; description?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex w-full flex-col gap-8">
      <header className="flex min-w-0 flex-col gap-1">
        <h1 className="m-0 font-bk-display text-[32px] leading-[1.15] font-bold">{props.title}</h1>
        {props.description !== undefined && (
          <div className="text-[14px] text-bk-subtle">{props.description}</div>
        )}
      </header>
      {props.children}
    </div>
  );
}
