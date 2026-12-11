/// <reference types="vite/client" />

/// `vite.config.ts` defines the first two, with the local stack as the default.
interface ImportMetaEnv {
  readonly VITE_PLAYGROUND_SERVICE: string;
  readonly VITE_PLAYGROUND_RPC: string;
  /// The RPC that a hosted build calls from the browser. `src/rpc.ts` reads it.
  readonly VITE_PLAYGROUND_PAGE_RPC?: string;
  readonly VITE_PLAYGROUND_REVIEW_RPC?: string;
}
