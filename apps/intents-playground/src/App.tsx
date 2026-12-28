import type { ListedImplementation, ListedInterface } from "@intents/client/service";
import { useEffect, useState } from "react";
import type { Wallet } from "@/api";
import { InterfacePage } from "@/components/InterfacePage";
import { LabelRunDialog } from "@/components/LabelRunDialog";
import { Notice } from "@/components/Notice";
import { Pending, Quiet } from "@/components/Pending";
import { RegistrySidebar } from "@/components/RegistrySidebar";
import { SettingsRunDialog } from "@/components/SettingsRunDialog";
import { SidePanel, type Tab } from "@/components/SidePanel";
import { VectorWallets } from "@/components/VectorWallets";
import { describe } from "@/errors";
import type { Output } from "@/intent";
import { useAdapterMode, useRefreshRing, useRegistry, useWallets } from "@/queries";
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

function RegistryApp() {
  const registry = useRegistry();
  const wallets = useWallets();
  const [tab, setTab] = useState<Tab>("try");
  const [tamper, setTamper] = useState(false);
  const [output, setOutput] = useState<Output>("transaction");
  const adapter = useAdapterMode();
  const refreshRing = useRefreshRing();

  const selection = useSelection(registry.data);
  const { listed } = selection;
  const form = useIntentRequest(
    listed,
    wallets.data ?? [],
    selection.pinned,
    selection.showUnapproved,
    output
  );
  const { selected } = form;
  const malicious = adapter.data === true && adapter.variables === true;
  const selectedImplementation =
    registry.data?.implementations.find((implementation) => implementation.id === selected?.id) ??
    null;
  if (registry.data === undefined) {
    const failure = registry.error ?? wallets.error;

    return <Loading error={failure === null ? null : describe(failure)} />;
  }

  return (
    <div className="flex min-h-dvh max-md:flex-col">
      <RegistrySidebar
        registry={registry.data}
        selectedInterface={selection.selectedInterface}
        selectedImplementation={selected?.id ?? null}
        showUnapproved={selection.showUnapproved}
        onShowUnapproved={selection.setShowUnapproved}
        onSelectInterface={(address) => selection.selectInterface(address, null)}
        onSelectImplementation={selection.selectImplementation}
      />
      <main className={MAIN}>
        <div className="grid min-w-0 gap-(--layout-app-section-gap) xl:grid-cols-2">
          <InterfaceView
            listed={listed}
            form={form}
            wallets={wallets.data ?? []}
            implementation={selectedImplementation}
            onPin={selection.setPinned}
          />
          <SidePanel
            tab={tab}
            request={form.request}
            requestKey={JSON.stringify({ request: form.request, tamper, malicious })}
            listed={listed}
            implementation={selectedImplementation}
            recipe={selected?.recipe ?? null}
            read={form.document?.read === true}
            organizations={registry.data.organizations}
            wallets={wallets.data ?? []}
            output={output}
            onOutput={setOutput}
            tamper={tamper}
            malicious={malicious}
            onMalicious={(on) => adapter.mutate(on)}
            ready={selected !== null && form.feePayer !== ""}
            onTab={setTab}
            onTamper={setTamper}
            onSent={refreshRing}
          />
        </div>
        {adapter.isError && (
          <Notice tone="danger">The Jupiter wrapper does not answer on :8791.</Notice>
        )}
      </main>
      <LabelRunDialog />
      <SettingsRunDialog />
    </div>
  );
}

interface InterfaceViewProps {
  listed: ListedInterface | null;
  form: ReturnType<typeof useIntentRequest>;
  wallets: Wallet[];
  implementation: ListedImplementation | null;
  onPin: (implementation: string) => void;
}

function InterfaceView({ listed, form, wallets, implementation, onPin }: InterfaceViewProps) {
  if (listed === null || form.document === null) {
    return <Quiet>Select an interface.</Quiet>;
  }

  return (
    <InterfacePage
      listed={listed}
      request={form.request}
      document={form.document}
      values={form.values}
      wallets={wallets}
      suggestions={form.suggestions}
      feePayer={form.feePayer}
      candidates={form.candidates}
      implementation={implementation}
      candidatesError={form.matches.error === null ? null : describe(form.matches.error)}
      selected={form.selected}
      earlier={form.earlier}
      chaining={form.chaining}
      onAddIntent={form.addIntent}
      onRemoveLastIntent={form.removeLastIntent}
      onValue={form.setValue}
      onFeePayer={form.setFeePayer}
      onSelect={(candidate) => onPin(candidate.id)}
    />
  );
}

function Loading({ error }: { error: string | null }) {
  return (
    <main className={MAIN}>
      <div className="mx-auto flex w-full max-w-(--container-prose) flex-col gap-md py-(--layout-app-section-y)">
        <h1 className="type-heading-xl text-strong">Intents playground</h1>
        {error === null ? (
          <Pending>Reading the registry…</Pending>
        ) : (
          <>
            <Notice tone="danger">
              <p className="whitespace-pre-line">{error}</p>
            </Notice>
            <Quiet>
              Start a surfnet, run <code className="type-mono-inline">node e2e/playground.mjs</code>
              , then start the service with its wallets, as{" "}
              <code className="type-mono-inline">apps/intents-playground/README.md</code> shows.
            </Quiet>
          </>
        )}
      </div>
    </main>
  );
}
