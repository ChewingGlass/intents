import type { ListedImplementation, Registry } from "@intents/client/service";
import {
  RiBookOpenFill,
  RiBookOpenLine,
  RiSafe2Fill,
  RiSafe2Line,
  RiSearchLine,
} from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { icon } from "@solana/ui/icon";
import { Input } from "@solana/ui/input";
import { Sidebar } from "@solana/ui/sidebar";
import { useState } from "react";
import { LabelsSection } from "@/components/LabelsSection";
import { RegistryTree } from "@/components/RegistryTree";
import { Switch } from "@/components/Switch";
import { useBunkerMode } from "@/queries";

const BrandIcon = icon(RiBookOpenLine, RiBookOpenFill);
const VectorIcon = icon(RiSafe2Line, RiSafe2Fill);

export interface SidebarProps {
  registry: Registry;
  selectedInterface: string | null;
  selectedImplementation: string | null;
  showUnapproved: boolean;
  onShowUnapproved: (show: boolean) => void;
  onSelectInterface: (address: string) => void;
  onSelectImplementation: (implementation: ListedImplementation) => void;
}

/// On a phone, the collapsed sidebar is a bar across the top that holds only its trigger, and the
/// open sidebar covers the page. The bar keeps its height while the sidebar is open. The wallet's
/// sidebar does the same.
const PHONE_BAR =
  "max-md:z-30 max-md:h-auto max-md:min-h-[calc(3*var(--padding-xs)+var(--size-icon-sm)+2*var(--padding-sm))] max-md:bg-page max-md:shadow-[0_1px_0_var(--border-separator)]";
const PHONE_NAV =
  "max-md:data-collapsed:h-auto max-md:data-collapsed:w-full max-md:data-collapsed:[&>:not(:first-child)]:hidden max-md:not-data-collapsed:fixed max-md:not-data-collapsed:inset-y-0 max-md:not-data-collapsed:start-0 max-md:not-data-collapsed:w-[min(100vw,var(--layout-sidebar-w))] max-md:not-data-collapsed:bg-page max-md:not-data-collapsed:shadow-elevation-3";
const PHONE_HEADER = "max-md:group-data-collapsed/sidebar:[&>:not([data-sidebar-trigger])]:hidden";

const onPhone = () => matchMedia("(max-width: 767px)").matches;

/// On a phone the open sidebar covers the page, so it closes when the person picks an interface or
/// an implementation.
function usePhoneCollapse(shown: string) {
  const [collapsed, setCollapsed] = useState(onPhone);
  const [shownFor, setShownFor] = useState(shown);

  if (shownFor !== shown) {
    setShownFor(shown);
    if (onPhone()) setCollapsed(true);
  }

  return { collapsed, setCollapsed };
}

export function RegistrySidebar(props: SidebarProps) {
  const [query, setQuery] = useState("");
  const bunkerMode = useBunkerMode();
  const { collapsed, setCollapsed } = usePhoneCollapse(
    `${props.selectedInterface} ${props.selectedImplementation}`
  );

  return (
    <div className={`sticky top-0 h-dvh shrink-0 ${PHONE_BAR}`}>
      <Sidebar.Root
        aria-label="Registry"
        collapsed={collapsed}
        onCollapsedChange={setCollapsed}
        className={`overflow-y-auto ${PHONE_NAV}`}
      >
        <Sidebar.Header className={PHONE_HEADER}>
          <Sidebar.Item href="#registry">
            <Avatar.Root shape="square" className="bg-brand text-on-brand">
              <BrandIcon aria-hidden />
            </Avatar.Root>
            Intents registry
          </Sidebar.Item>
          <Sidebar.Trigger className="md:hidden" />
        </Sidebar.Header>

        <div className="flex items-center gap-xs px-2xs">
          <RiSearchLine aria-hidden className="size-icon-sm shrink-0 text-subtle" />
          <Input
            type="search"
            size="sm"
            placeholder="Search interfaces"
            aria-label="Search interfaces and implementations"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>

        <RegistryTree {...props} query={query} />

        {bunkerMode && <LabelsSection />}

        <Sidebar.Footer>
          <div className="px-sm">
            <Switch
              label="Show unapproved implementations"
              checked={props.showUnapproved}
              onChange={props.onShowUnapproved}
            />
          </div>
          <Sidebar.Group>
            <Sidebar.Item href="#vectors">
              <VectorIcon />
              Vector wallets
            </Sidebar.Item>
          </Sidebar.Group>
        </Sidebar.Footer>
      </Sidebar.Root>
    </div>
  );
}
