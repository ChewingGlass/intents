import "./main.css";

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRoot } from "react-dom/client";

import { relyingParty } from "@/devnet/passkey-vault/relying-party";

import { App } from "./App";
import { SignatureConfirmation } from "./SignatureConfirmation";

// A mainnet page whose passkey signs in the wallet's own origin stops here, before it renders.
relyingParty();

// The viewer sets `data-theme` on the root for an explicit choice, and nothing for "system". The
// design system reads `data-mode`, so the page keeps the two in step.
const root = document.documentElement;
const darkQuery = matchMedia("(prefers-color-scheme: dark)");

function syncMode() {
  const chosen = root.getAttribute("data-theme");
  root.dataset.mode =
    chosen === "dark" || chosen === "light" ? chosen : darkQuery.matches ? "dark" : "light";
}

syncMode();
darkQuery.addEventListener("change", syncMode);
new MutationObserver(syncMode).observe(root, { attributes: true, attributeFilter: ["data-theme"] });
root.dataset.icon = "line";

const container = document.getElementById("root");
/// Devnet answers change only when something lands, and each landing refetches what it changed.
const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: 1, refetchOnWindowFocus: false } },
});

if (container !== null) {
  createRoot(container).render(
    <QueryClientProvider client={queryClient}>
      <App />
      <SignatureConfirmation />
    </QueryClientProvider>
  );
}
