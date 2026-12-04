// The connected session, for the components that sign: the owner's wallet and the fee payer.

import { createContext, useContext } from "react";

import type { Session } from "@/devnet/session";

export const SessionContext = createContext<Session | null>(null);

export function useSession(): Session {
  const session = useContext(SessionContext);
  if (session === null) throw new Error("useSession needs a connected session");

  return session;
}
