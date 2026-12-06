/// <reference types="vite/client" />

/// `vite.config.ts` defines both, with the local stack as the default.
interface ImportMetaEnv {
  readonly VITE_PLAYGROUND_SERVICE: string;
  readonly VITE_PLAYGROUND_RPC: string;
}
