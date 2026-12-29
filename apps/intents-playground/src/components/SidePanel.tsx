import type {
  ListedImplementation,
  ListedInterface,
  Recipe,
  Registry,
} from "@intents/client/service";
import { recipeOf } from "@intents/client/service";
import { Tabs } from "@solana/ui/tabs";
import type { Wallet } from "@/api";
import { spendsFrom } from "@/bunker-run";
import { BuilderFacts } from "@/components/BuilderFacts";
import { BunkerConsole } from "@/components/BunkerConsole";
import { Console } from "@/components/Console";
import { Details } from "@/components/Details";
import { HeldRequest } from "@/components/HeldRequest";
import { indexAuthority, PublishedDocument, VersionRow } from "@/components/IndexDocument";
import { InterfaceTab } from "@/components/InterfaceTab";
import { Quiet } from "@/components/Pending";
import { AddressRow, Rows } from "@/components/Plan";
import { ReadConsole } from "@/components/ReadConsole";
import { Switch } from "@/components/Switch";
import type { Hold } from "@/held";
import type { Output } from "@/intent";
import { useBunker, useImplementationVersion } from "@/queries";
import { LOCAL_STACK } from "@/rpc";

export type Tab = "try" | "interface" | "implementation";

interface Props {
  tab: Tab;
  request: object;
  requestKey: string;
  listed: ListedInterface | null;
  implementation: ListedImplementation | null;
  /// The selected implementation's recipe, as the service matched it.
  recipe: Recipe | null;
  /// The interface reads chain state, so the run reads and signs nothing.
  read: boolean;
  organizations: Registry["organizations"];
  wallets: Wallet[];
  output: Output;
  tamper: boolean;
  malicious: boolean;
  onMalicious: (malicious: boolean) => void;
  ready: boolean;
  /// What the request still needs. The page sends it only when this is empty.
  holds: Hold[];
  feePayer: string;
  onFeePayer: (address: string) => void;
  onTab: (tab: Tab) => void;
  onOutput: (output: Output) => void;
  onTamper: (tamper: boolean) => void;
  onSent: (signature: string) => void;
}

const TABS: { key: Tab; label: string }[] = [
  { key: "try", label: "Try it" },
  { key: "interface", label: "Interface" },
  { key: "implementation", label: "Implementation" },
];

const isTab = (value: unknown): value is Tab => TABS.some((tab) => tab.key === value);

export function SidePanel(props: Props) {
  return (
    <section className="flex min-w-0 flex-col gap-lg">
      <Tabs.Root
        value={props.tab}
        onValueChange={(value) => {
          if (isTab(value)) props.onTab(value);
        }}
      >
        <Tabs.List aria-label="Side panel">
          {TABS.map((tab) => (
            <Tabs.Tab key={tab.key} value={tab.key}>
              {tab.label}
            </Tabs.Tab>
          ))}
          <Tabs.Indicator />
        </Tabs.List>

        {/* The run stays mounted under the other tabs, so a look at a document keeps it. */}
        <Tabs.Panel value="try" keepMounted className="flex min-w-0 flex-col gap-lg pt-lg">
          <HeldRequest
            holds={props.holds}
            wallets={props.wallets}
            feePayer={props.feePayer}
            onFeePayer={props.onFeePayer}
          />
          <TryTab {...props} />
        </Tabs.Panel>
        <Tabs.Panel value="interface" className="flex min-w-0 flex-col gap-md pt-lg">
          <InterfaceTab listed={props.listed} organizations={props.organizations} />
        </Tabs.Panel>
        <Tabs.Panel value="implementation" className="flex min-w-0 flex-col gap-md pt-lg">
          <ImplementationTab
            implementation={props.implementation}
            organizations={props.organizations}
          />
        </Tabs.Panel>
      </Tabs.Root>
    </section>
  );
}

function TryTab(props: Props) {
  if (props.read)
    return <ReadConsole key={props.requestKey} request={props.request} ready={props.ready} />;

  return <WriteTab {...props} />;
}

function WriteTab(props: Props) {
  const bunker = useBunker().data ?? null;
  const viaBunker = bunker !== null && spendsFrom(props.request, bunker.systemWallet);

  return (
    <>
      {viaBunker ? (
        <BunkerConsole
          key={props.requestKey}
          request={props.request}
          bunker={bunker}
          ready={props.ready}
          onSent={props.onSent}
        />
      ) : (
        <Console
          key={props.requestKey}
          request={props.request}
          recipe={props.recipe}
          tamper={props.tamper}
          ready={props.ready}
          wallets={props.wallets}
          onSent={props.onSent}
        />
      )}
      <Attacks {...props} />
      <Options {...props} />
    </>
  );
}

/// Switches that attack a plan. Each one ends in a refusal that the run shows.
function Attacks(props: Props) {
  const attackable = props.recipe !== "shielded";

  if (!attackable && props.recipe !== "remote") return null;

  return (
    <div className="flex flex-col gap-md">
      <h2 className="type-heading-xs text-strong">Try to break it</h2>
      {props.recipe === "remote" && LOCAL_STACK && (
        <Switch
          label="Malicious endpoint"
          sub="The Jupiter wrapper also approves an attacker for your tokens."
          checked={props.malicious}
          onChange={props.onMalicious}
        />
      )}
      {attackable && (
        <Switch
          label="Tamper with the transaction"
          sub="The service changes one byte after it plans."
          checked={props.tamper}
          onChange={props.onTamper}
        />
      )}
    </div>
  );
}

/// What the plan returns. It is a field of the request.
function Options(props: Props) {
  if (props.recipe === "remote transaction") return null;

  return (
    <Details summary="Request options">
      <Switch
        label="Instructions only"
        sub="You compile the transaction yourself."
        checked={props.output === "instructions"}
        onChange={(checked) => props.onOutput(checked ? "instructions" : "transaction")}
      />
    </Details>
  );
}

function ImplementationTab({
  implementation,
  organizations,
}: {
  implementation: ListedImplementation | null;
  organizations: Registry["organizations"];
}) {
  const read = useImplementationVersion(implementation?.id ?? null, implementation?.shown ?? null);
  const published = read.data ?? null;

  if (implementation === null) {
    return <Quiet>Select an implementation to see its definition.</Quiet>;
  }

  const update = indexAuthority(
    implementation.updateAuthority,
    implementation.organization,
    organizations
  );

  return (
    <>
      <div className="flex min-w-0 flex-col gap-2xs">
        <h2 className="type-body-md-strong text-strong wrap-anywhere">{implementation.id}</h2>
        <p className="type-body-sm text-subtle">
          {implementation.shown} · {published?.document.cluster ?? "unknown cluster"} ·{" "}
          {published === null ? "unknown" : recipeOf(published.document)} recipe ·{" "}
          {implementation.approved ? "approved" : "unapproved"}
        </p>
      </div>
      <Rows label="Implementation index">
        <AddressRow label="Index" address={implementation.address} />
        <AddressRow label="Update authority" address={update.address} sub={update.sub} />
        {implementation.versions.map((entry) => (
          <VersionRow
            key={entry.version}
            kind="implementation"
            id={implementation.id}
            entries={implementation.versions}
            entry={entry}
            status={`${CHECKED[entry.tier] ?? "unknown checks"}, ${entry.removed ? "removed" : entry.approved ? "approved" : "not approved"}`}
          />
        ))}
      </Rows>
      {published !== null && <BuilderFacts published={published} />}
      {implementation.shown === null ? (
        <Quiet>No version of this implementation is published.</Quiet>
      ) : (
        <PublishedDocument noun="implementation" read={read} />
      )}
    </>
  );
}

/// What the chain checks of an implementation, by the registry's trust tier.
const CHECKED: Record<number, string> = {
  1: "instructions rebuilt onchain",
  2: "guarantees checked onchain",
  3: "only simulated",
};
