import { type DiffRoute, diffOfHash } from "@intents/client/registry-links";
import type { ListedImplementation, Registry } from "@intents/client/service";
import { useEffect, useState } from "react";
import type { Wallet } from "@/api";
import { DiffPage } from "@/components/DiffPage";
import { InterfacePage } from "@/components/InterfacePage";
import { LabelRunDialog } from "@/components/LabelRunDialog";
import { LoadFailure } from "@/components/LoadFailure";
import { Notice } from "@/components/Notice";
import { Pending, Quiet } from "@/components/Pending";
import { RegistrySidebar } from "@/components/RegistrySidebar";
import { SettingsRunDialog } from "@/components/SettingsRunDialog";
import { SidePanel, type Tab } from "@/components/SidePanel";
import { VectorWallets } from "@/components/VectorWallets";
import { planHolds } from "@/held";
import type { Output } from "@/intent";
import { useAdapterMode, useRefreshRing, useRegistry, useWallets } from "@/queries";
import { LOCAL_STACK } from "@/rpc";
import { useIntentRequest, useSelection } from "@/workspace";

/// The page's content beside the sidebar, with the wallet's margins.
const MAIN =
  "flex min-w-0 flex-1 flex-col gap-xl pt-[calc(2*var(--padding-xs))] pb-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:pt-xs max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]";

export function App() {
  const [vector, setVector] = useState(location.hash === "#vectors");

  useEffect(() => {
    const update = () => setVector(location.hash === "#vectors");
    addEventListener("hashchange", update);
    return () => removeEventListener("hashchange", update);
  }, []);

  return vector ? <VectorWallets /> : <RegistryApp />;
}

/// The diff that the hash names. A choice in the sidebar closes it.
function useDiffRoute() {
  const [route, setRoute] = useState<DiffRoute | null>(() => diffOfHash(location.hash));

  useEffect(() => {
    const update = () => setRoute(diffOfHash(location.hash));
    addEventListener("hashchange", update);
    return () => removeEventListener("hashchange", update);
  }, []);

  return { route, close: () => setRoute(null) };
}

function RegistryApp() {
  const registry = useRegistry();
  const diff = useDiffRoute();
  const [output, setOutput] = useState<Output>("transaction");
  const selection = useSelection(registry.data);
  const wallets = useWallets().data ?? [];
  const form = useIntentRequest(
    selection.listed,
    wallets,
    selection.pinned,
    selection.showUnapproved,
    output
  );

  return (
    <div className="flex min-h-dvh max-md:flex-col">
      <RegistrySidebar
        registry={registry}
        selectedInterface={selection.selectedInterface}
        selectedImplementation={form.selected?.id ?? null}
        showUnapproved={selection.showUnapproved}
        onShowUnapproved={selection.setShowUnapproved}
        onSelectInterface={(address) => {
          diff.close();
          selection.selectInterface(address, null);
        }}
        onSelectImplementation={(implementation) => {
          diff.close();
          selection.selectImplementation(implementation);
        }}
      />
      <main className={MAIN}>
        {registry.data === undefined ? (
          <RegistryWaiting error={registry.error} />
        ) : diff.route !== null ? (
          <DiffPage route={diff.route} registry={registry.data} />
        ) : (
          <Workspace
            registry={registry.data}
            selection={selection}
            form={form}
            wallets={wallets}
            output={output}
            onOutput={setOutput}
          />
        )}
      </main>
      <LabelRunDialog />
      <SettingsRunDialog />
    </div>
  );
}

interface WorkspaceProps {
  registry: Registry;
  selection: ReturnType<typeof useSelection>;
  form: ReturnType<typeof useIntentRequest>;
  wallets: Wallet[];
  output: Output;
  onOutput: (output: Output) => void;
}

/// The selected interface beside its Try it console, or one column under the `xl` breakpoint.
function Workspace({ registry, selection, form, wallets, output, onOutput }: WorkspaceProps) {
  const [tab, setTab] = useState<Tab>("try");
  const [tamper, setTamper] = useState(false);
  const adapter = useAdapterMode();
  const refreshRing = useRefreshRing();
  const { selected } = form;
  const malicious = adapter.data === true && adapter.variables === true;
  const implementation =
    registry.implementations.find((listed) => listed.id === selected?.id) ?? null;
  const holds = planHolds({
    document: form.document,
    values: form.values,
    chained: new Set(Object.keys(form.chaining.picked)),
    selected,
    feePayer: form.feePayer,
    localStack: LOCAL_STACK,
  });

  return (
    <>
      <div className="grid min-w-0 gap-(--layout-app-section-gap) xl:grid-cols-2">
        <InterfaceView
          registry={registry}
          selection={selection}
          form={form}
          wallets={wallets}
          implementation={implementation}
        />
        {selection.listed?.shown != null && (
          <SidePanel
            tab={tab}
            request={form.request}
            requestKey={JSON.stringify({ request: form.request, tamper, malicious })}
            listed={selection.listed}
            implementation={implementation}
            recipe={selected?.recipe ?? null}
            read={form.document?.read === true}
            organizations={registry.organizations}
            wallets={wallets}
            output={output}
            onOutput={onOutput}
            tamper={tamper}
            malicious={malicious}
            onMalicious={(on) => adapter.mutate(on)}
            ready={holds.length === 0}
            holds={holds}
            feePayer={form.feePayer}
            onFeePayer={form.setFeePayer}
            onTab={setTab}
            onTamper={setTamper}
            onSent={refreshRing}
          />
        )}
      </div>
      {adapter.isError && (
        <Notice tone="danger">The Jupiter wrapper does not answer on :8791.</Notice>
      )}
    </>
  );
}

function InterfaceView(props: {
  registry: Registry;
  selection: ReturnType<typeof useSelection>;
  form: ReturnType<typeof useIntentRequest>;
  wallets: Wallet[];
  implementation: ListedImplementation | null;
}) {
  const { form } = props;
  const { listed } = props.selection;

  if (listed === null) {
    return (
      <Quiet>
        {props.registry.interfaces.length === 0
          ? "Nothing is published yet."
          : "Select an interface."}
      </Quiet>
    );
  }

  if (listed.shown === null) return <Quiet>No version of {listed.id} is published.</Quiet>;

  if (form.document === null) {
    return form.documentRead.error === null ? (
      <Pending>Reading the interface…</Pending>
    ) : (
      <LoadFailure
        what={`${listed.id} did not load.`}
        error={form.documentRead.error}
        onRetry={form.documentRead.refetch}
      />
    );
  }

  return (
    <InterfacePage
      listed={listed}
      request={form.request}
      document={form.document}
      values={form.values}
      wallets={props.wallets}
      suggestions={form.suggestions}
      feePayer={form.feePayer}
      candidates={form.candidates}
      implementation={props.implementation}
      candidatesFailure={
        form.matches.error === null
          ? null
          : { error: form.matches.error, retry: form.matches.refetch }
      }
      selected={form.selected}
      earlier={form.earlier}
      chaining={form.chaining}
      onAddIntent={form.addIntent}
      onRemoveLastIntent={form.removeLastIntent}
      onValue={form.setValue}
      onFeePayer={form.setFeePayer}
      onSelect={(candidate) => props.selection.setPinned(candidate.id)}
    />
  );
}

/// The main column while the registry loads, or the way to start the stack when it does not.
function RegistryWaiting({ error }: { error: Error | null }) {
  if (error === null) return <Pending>Reading the registry…</Pending>;

  return (
    <div className="flex max-w-(--container-prose) flex-col gap-md">
      <h1 className="type-heading-xl text-strong">Intents playground</h1>
      <Quiet>
        The page reads the registry from the intents service. Locally, start a surfnet, run{" "}
        <code className="type-mono-inline">node e2e/playground.mjs</code>, then start the service
        with its wallets, as{" "}
        <code className="type-mono-inline">apps/intents-playground/README.md</code> shows.
      </Quiet>
    </div>
  );
}
