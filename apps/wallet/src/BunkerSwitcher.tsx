// The bunker in use, and the other bunkers of the owner's key. The balances, the contacts, the scope
// and the owner key belong to the bunker in use, so the switcher sits above those pages.

import { MIGRATED_WALLET_WARNING } from "@intents/client/vector-confirmed-wallet";
import { heldText, SOL_DECIMALS } from "@intents/command/model/holdings";
import {
  RiAddLine,
  RiAlertFill,
  RiArrowDownSLine,
  RiCheckLine,
  RiSettings3Line,
  RiShieldKeyholeFill,
  RiShieldKeyholeLine,
} from "@remixicon/react";
import { Alert } from "@solana/ui/alert";
import { Avatar } from "@solana/ui/avatar";
import { icon } from "@solana/ui/icon";
import { Popover } from "@solana/ui/popover";
import { Sidebar } from "@solana/ui/sidebar";
import { useState } from "react";

import { useLamports } from "@/devnet/queries";
import { startsUnasked } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import type { VectorWallet } from "@/devnet/vector";
import { hashOf } from "./Shell";
import { useWalletLabel, WalletTitle } from "./WalletTitle";

const BrandIcon = icon(RiShieldKeyholeLine, RiShieldKeyholeFill);

const ROW =
  "flex min-h-12 w-full items-center gap-sm rounded-item px-sm text-start type-body-sm text-strong outline-none hover:bg-emphasized focus-visible:focus-ring md:min-h-10 [&>svg]:size-icon-sm [&>svg]:shrink-0 [&>svg]:text-subtle";

/// The first pick of a bunker that must not start by itself shows the warning, and the second
/// pick switches.
export function useGuardedSwitch(wallet: VectorWallet, onSwitch: (wallet: VectorWallet) => void) {
  const { owner } = useSession();
  const [warned, setWarned] = useState(false);

  return {
    warned,
    select: () => (warned || startsUnasked(owner, wallet) ? onSwitch(wallet) : setWarned(true)),
  };
}

function BunkerRow(props: { wallet: VectorWallet; onSwitch: (wallet: VectorWallet) => void }) {
  const { wallet } = props;
  const session = useSession();
  const label = useWalletLabel(wallet);
  const sol = useLamports(wallet.vault).data;
  const current = wallet.address === session.wallet.address;
  const guarded = useGuardedSwitch(wallet, props.onSwitch);

  return (
    <li className="flex flex-col gap-2xs">
      <button
        type="button"
        className={ROW}
        aria-current={current ? "true" : undefined}
        disabled={current}
        onClick={guarded.select}
      >
        <span className="flex min-w-0 flex-1 flex-col">
          <WalletTitle label={label} />
          <span className="type-body-xs text-subtle tabular-nums">
            {sol === undefined
              ? "…"
              : `${heldText({ units: String(sol), decimals: SOL_DECIMALS })} SOL`}
          </span>
        </span>
        {current && <RiCheckLine aria-label="In use" className="text-brand" />}
        {guarded.warned && !current && <span className="type-body-xs-strong">Use anyway</span>}
      </button>
      {guarded.warned && !current && (
        <Alert.Root tone="warning">
          <RiAlertFill aria-hidden />
          <Alert.Description>{MIGRATED_WALLET_WARNING}</Alert.Description>
        </Alert.Root>
      )}
    </li>
  );
}

/// The key's bunkers, then the ways to open and manage them.
function BunkerList(props: { onSwitch: (wallet: VectorWallet) => void; onLeave?: () => void }) {
  const session = useSession();

  return (
    <div className="flex flex-col gap-2xs">
      <ul aria-label="Your bunkers" className="flex flex-col gap-2xs">
        {session.wallets.map((wallet) => (
          <BunkerRow key={wallet.address} wallet={wallet} onSwitch={props.onSwitch} />
        ))}
      </ul>
      <a className={ROW} href={hashOf({ page: "wallets" })} onClick={props.onLeave}>
        <RiAddLine aria-hidden />
        Open a new bunker
      </a>
      <a className={ROW} href={hashOf({ page: "wallets" })} onClick={props.onLeave}>
        <RiSettings3Line aria-hidden />
        Manage bunkers
      </a>
    </div>
  );
}

/// The switcher at the top of the sidebar: the bunker in use, which opens the list of the others.
export function BunkerSwitcher(props: { onSwitch: (wallet: VectorWallet) => void }) {
  const session = useSession();
  const label = useWalletLabel(session.wallet);
  const [open, setOpen] = useState(false);

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Sidebar.Item
        render={<Popover.Trigger />}
        aria-label={`Bunker in use: ${label.name}. Switch bunker`}
      >
        <Avatar.Root shape="square" className="bg-brand text-on-brand">
          <BrandIcon aria-hidden />
        </Avatar.Root>
        <span
          className={`min-w-0 flex-1 truncate ${label.kind === "fallback" ? "type-body-sm text-subtle italic" : "type-body-sm-strong"}`}
        >
          {label.name}
        </span>
        <RiArrowDownSLine aria-hidden className="size-icon-sm text-subtle" />
      </Sidebar.Item>
      <Popover.Portal>
        <Popover.Positioner>
          <Popover.Popup aria-label="Switch bunker" className="flex w-72 flex-col gap-xs">
            <BunkerList
              onSwitch={(wallet) => {
                setOpen(false);
                props.onSwitch(wallet);
              }}
              onLeave={() => setOpen(false)}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
