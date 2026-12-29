import "./main.css";

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRoot } from "react-dom/client";

import { relyingParty } from "@/devnet/passkey-vault/relying-party";

import { App } from "./App";
import { followColorMode } from "./color-mode";
import { OneWayConfirmation } from "./OneWayWarning";
import { SignatureConfirmation } from "./SignatureConfirmation";

// A mainnet page whose passkey signs in the wallet's own origin stops here, before it renders.
relyingParty();

followColorMode();

const container = document.getElementById("root");
/// Devnet answers change only when something lands, and each landing refetches what it changed.
const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: 1, refetchOnWindowFocus: false } },
});

if (container !== null) {
  createRoot(container).render(
    <QueryClientProvider client={queryClient}>
      <App />
      <OneWayConfirmation />
      <SignatureConfirmation />
    </QueryClientProvider>
  );
}
