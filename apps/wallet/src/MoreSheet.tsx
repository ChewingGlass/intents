// The pages and controls that the bottom bar has no room for: the bunker switcher, the owner key,
// the multisigs, the registry, and the account's own controls.

import {
  RiAddLine,
  RiExternalLinkLine,
  RiForbidLine,
  RiKey2Line,
  RiLogoutBoxRLine,
  RiTeamLine,
} from "@remixicon/react";
import { Badge } from "@solana/ui/badge";
import { Drawer } from "@solana/ui/drawer";
import { type ReactElement, type ReactNode, useState } from "react";

import { REGISTRY_URL } from "@/devnet/config";
import type { WalletState } from "./data";
import { hashOf, waitingOnYou } from "./Shell";

export interface MoreSheetProps {
  wallet: WalletState;
  /// The bunker switcher, which lists the key's bunkers.
  switcher?: ReactNode;
  onCancelTexts: () => void;
  onDisconnect: () => void;
}

const ROW =
  "flex min-h-12 w-full items-center gap-sm rounded-item px-sm text-start type-body-md text-strong outline-none hover:bg-emphasized focus-visible:focus-ring [&>svg]:size-icon-md [&>svg]:shrink-0 [&>svg]:text-subtle";

function Section(props: { label: string; children: ReactNode }) {
  return (
    <section aria-label={props.label} className="flex flex-col">
      <h3 className="px-sm pb-2xs type-body-xs-strong text-subtle">{props.label}</h3>
      {props.children}
    </section>
  );
}

/// A page link changes the route, and the bottom bar then mounts the sheet again, closed.
export function MoreSheet(props: MoreSheetProps & { trigger: ReactElement }) {
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);

  return (
    <Drawer.Root open={open} onOpenChange={setOpen}>
      <Drawer.Trigger render={props.trigger} />
      <Drawer.Portal>
        <Drawer.Backdrop />
        <Drawer.Viewport>
          <Drawer.Popup>
            <Drawer.Content>
              <Drawer.Header>
                <Drawer.Title>More</Drawer.Title>
              </Drawer.Header>
              <div className="flex flex-col gap-lg">
                {props.switcher}
                <MorePages {...props} />
                <Section label="Account">
                  <a className={ROW} href={REGISTRY_URL} target="_blank" rel="noreferrer">
                    Registry
                    <RiExternalLinkLine aria-label="Opens in a new tab" className="ms-auto" />
                  </a>
                  <button
                    type="button"
                    className={ROW}
                    onClick={() => {
                      close();
                      props.onCancelTexts();
                    }}
                  >
                    <RiForbidLine aria-hidden />
                    Cancel unsent messages
                  </button>
                  <button
                    type="button"
                    className={ROW}
                    onClick={() => {
                      close();
                      props.onDisconnect();
                    }}
                  >
                    <RiLogoutBoxRLine aria-hidden />
                    Disconnect
                  </button>
                </Section>
              </div>
            </Drawer.Content>
          </Drawer.Popup>
        </Drawer.Viewport>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

/// The owner key and each followed multisig, with the proposals that wait on the bunker.
function MorePages(props: MoreSheetProps) {
  const { wallet } = props;

  return (
    <>
      <Section label="This bunker">
        <a className={ROW} href="#rotation">
          <RiKey2Line aria-hidden />
          Owner key
        </a>
      </Section>
      <Section label="Multisigs">
        {wallet.multisigs.map((multisig) => (
          <a
            key={multisig.address}
            className={ROW}
            href={hashOf({ page: "multisig", address: multisig.address })}
          >
            <RiTeamLine aria-hidden />
            <span className="min-w-0 flex-1 truncate">{multisig.name}</span>
            {waitingOnYou(multisig, wallet.vault) > 0 && (
              <Badge size="sm">{waitingOnYou(multisig, wallet.vault)}</Badge>
            )}
          </a>
        ))}
        <a className={ROW} href="#join">
          <RiAddLine aria-hidden />
          Create or add a multisig
        </a>
      </Section>
    </>
  );
}
