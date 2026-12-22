/// An account as the page's own RPC answers it. Its bytes mean nothing until a reader checks which
/// program owns them.
export interface PageAccount {
  owner: string;
  data: Uint8Array;
}

/// An account from the page's own RPC, or `null` when it does not exist.
export type ReadAccount = (address: string) => Promise<PageAccount | null>;
