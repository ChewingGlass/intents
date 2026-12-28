import {
  deprecationText,
  type ListedImplementation,
  type ListedIndex,
  type Registry,
} from "@intents/client/service";
import { Badge } from "@solana/ui/badge";
import { Sidebar } from "@solana/ui/sidebar";
import { useState } from "react";
import { LoadFailure } from "@/components/LoadFailure";
import { Pending } from "@/components/Pending";
import { useCircuitVersion } from "@/queries";
import {
  ancestorKeys,
  HOME_ORGANIZATION,
  type InterfaceLeaf,
  type PlacedLeaf,
  registryTree,
  type TreeGroup,
} from "@/registry-tree";

export interface TreeProps {
  registry: Registry;
  query: string;
  selectedInterface: string | null;
  selectedImplementation: string | null;
  showUnapproved: boolean;
  onSelectInterface: (address: string) => void;
  onSelectImplementation: (implementation: ListedImplementation) => void;
}

/// Which groups of the tree are open, and whether a search filters it.
interface Accordion {
  searching: boolean;
  isOpen: (key: string) => boolean;
  toggle: (key: string) => void;
}

/// A row's indent by its depth under its organization. The names are whole, so Tailwind finds them.
const INDENTS = [
  "[--sidebar-indent:0px]",
  "[--sidebar-indent:0px]",
  "[--sidebar-indent:var(--gap-md)]",
  "[--sidebar-indent:calc(2*var(--gap-md))]",
  "[--sidebar-indent:calc(3*var(--gap-md))]",
  "[--sidebar-indent:calc(4*var(--gap-md))]",
];

const indent = (depth: number) => INDENTS[Math.min(depth, INDENTS.length - 1)];

/// The registry as an accordion. The home organization and the groups that hold the selected
/// interface start open. A search opens every group that holds a match.
export function RegistryTree(props: TreeProps) {
  const accordion = useAccordion(props);
  const visible = props.registry.implementations.filter(
    (implementation) => props.showUnapproved || implementation.approved
  );
  const trees = registryTree(props.registry, visible, props.query);

  return (
    <>
      {trees.map((tree) => (
        <Organization key={tree.key} group={tree} accordion={accordion} {...props} />
      ))}
    </>
  );
}

function useAccordion(props: TreeProps): Accordion {
  const [browseToggles, setBrowseToggles] = useState<Record<string, boolean>>({});
  const [searchToggles, setSearchToggles] = useState<Record<string, boolean>>({});
  const [searched, setSearched] = useState(props.query);
  const selected = props.registry.interfaces.find(
    (listed) => listed.address === props.selectedInterface
  );
  const selectedAncestors = new Set(selected === undefined ? [] : ancestorKeys(selected));
  const searching = props.query.trim() !== "";

  if (searched !== props.query) {
    setSearched(props.query);
    setSearchToggles({});
  }

  const isOpen = (key: string) =>
    searching
      ? (searchToggles[key] ?? true)
      : (browseToggles[key] ?? (key === HOME_ORGANIZATION || selectedAncestors.has(key)));
  const toggle = (key: string) =>
    searching
      ? setSearchToggles({ ...searchToggles, [key]: !isOpen(key) })
      : setBrowseToggles({ ...browseToggles, [key]: !isOpen(key) });

  return { searching, isOpen, toggle };
}

interface NodeProps extends TreeProps {
  accordion: Accordion;
}

function Organization(props: NodeProps & { group: TreeGroup }) {
  const { group, accordion } = props;

  return (
    <Sidebar.Section
      open={accordion.isOpen(group.key)}
      onOpenChange={() => accordion.toggle(group.key)}
    >
      <Sidebar.GroupLabel title={group.key}>
        <Sidebar.SectionTrigger>
          {group.label} <span className="text-muted">{group.leafCount}</span>
        </Sidebar.SectionTrigger>
      </Sidebar.GroupLabel>
      <Sidebar.SectionPanel>
        <Children {...props} depth={1} />
      </Sidebar.SectionPanel>
    </Sidebar.Section>
  );
}

function Children(props: NodeProps & { group: TreeGroup; depth: number }) {
  return (
    <>
      {props.group.groups.map((child) => (
        <GroupItem key={child.key} {...props} group={child} />
      ))}
      {props.group.leaves.map((placed) => (
        <LeafItem key={placed.key} {...props} placed={placed} />
      ))}
    </>
  );
}

/// A group of names that share a prefix.
function GroupItem(props: NodeProps & { group: TreeGroup; depth: number }) {
  const { group, depth, accordion } = props;

  return (
    <Sidebar.Section
      open={accordion.isOpen(group.key)}
      onOpenChange={() => accordion.toggle(group.key)}
    >
      <Sidebar.Item render={<Sidebar.SectionTrigger />} className={indent(depth)} title={group.key}>
        {group.label}
        <span className="type-body-xs text-muted">{group.leafCount}</span>
      </Sidebar.Item>
      <Sidebar.SectionPanel>
        <Children {...props} depth={depth + 1} />
      </Sidebar.SectionPanel>
    </Sidebar.Section>
  );
}

function LeafItem(props: NodeProps & { placed: PlacedLeaf; depth: number }) {
  const { leaf, path } = props.placed;
  const label = path.at(-1) ?? "";

  switch (leaf.kind) {
    case "interface":
      return <InterfaceItem {...props} leaf={leaf} label={label} />;
    case "implementation":
      return <ImplementationItem {...props} implementation={leaf.implementation} />;
    case "circuit":
      return <CircuitItem circuit={leaf.circuit} label={label} depth={props.depth} />;
  }
}

/// An interface. The selected one lists its implementations, and a search lists the ones it matches.
function InterfaceItem(props: NodeProps & { leaf: InterfaceLeaf; label: string; depth: number }) {
  const { leaf, accordion } = props;
  const open = props.selectedInterface === leaf.listed.address;
  const listedImplementations = open
    ? leaf.implementations
    : accordion.searching
      ? leaf.matchedImplementations
      : [];

  return (
    <>
      <Sidebar.Item
        render={<button type="button" />}
        selected={open}
        className={indent(props.depth)}
        title={leaf.listed.id}
        onClick={() => props.onSelectInterface(leaf.listed.address)}
      >
        {props.label}
        <span className="type-body-xs text-subtle">{leaf.listed.head ?? "no head"}</span>
      </Sidebar.Item>

      {listedImplementations.map((implementation) => (
        <ImplementationItem
          key={implementation.address}
          {...props}
          depth={props.depth + 1}
          implementation={implementation}
        />
      ))}
    </>
  );
}

function ImplementationItem(
  props: TreeProps & { implementation: ListedImplementation; depth: number }
) {
  const { implementation } = props;

  return (
    <Sidebar.Item
      render={<button type="button" />}
      selected={props.selectedImplementation === implementation.id}
      className={indent(props.depth)}
      title={implementation.id}
      onClick={() => props.onSelectImplementation(implementation)}
    >
      {implementation.name}
      {!implementation.approved && <Badge tone="warning">unapproved</Badge>}
      {implementation.deprecation !== null && (
        <Badge title={deprecationText(implementation.deprecation)}>deprecated</Badge>
      )}
      {implementation.paused && <Badge tone="warning">paused</Badge>}
    </Sidebar.Item>
  );
}

/// A circuit that shielded recipes prove with. It opens to show its pinned proving keys and sources.
function CircuitItem(props: { circuit: ListedIndex; label: string; depth: number }) {
  const { circuit } = props;
  const [open, setOpen] = useState(false);
  const version = circuit.head ?? circuit.versions.at(-1)?.version ?? null;
  const read = useCircuitVersion(circuit.id, version, open);
  const document = read.data?.document ?? null;

  return (
    <Sidebar.Section open={open} onOpenChange={setOpen}>
      <Sidebar.Item
        render={<Sidebar.SectionTrigger />}
        className={indent(props.depth)}
        title={circuit.id}
      >
        {props.label}
        <Badge>circuit</Badge>
        <span className="type-body-xs text-subtle">{version ?? "no head"}</span>
      </Sidebar.Item>
      <Sidebar.SectionPanel>
        <div className="flex min-w-0 flex-col gap-2xs px-sm py-xs type-body-xs text-subtle">
          {version === null && <p>No version of this circuit is published.</p>}
          {read.isLoading && <Pending>Reading the circuit…</Pending>}
          {read.error !== null && (
            <LoadFailure
              what="The circuit did not load."
              error={read.error}
              onRetry={read.refetch}
            />
          )}
          {document !== null && (
            <>
              <p>
                {document.protocol} · {document.proofSystem}
              </p>
              <p title={document.provingKeys}>proving keys {document.provingKeys.slice(0, 12)}…</p>
              {document.sources.map((source) => (
                <p key={source} className="truncate" title={source}>
                  {source}
                </p>
              ))}
            </>
          )}
        </div>
      </Sidebar.SectionPanel>
    </Sidebar.Section>
  );
}
