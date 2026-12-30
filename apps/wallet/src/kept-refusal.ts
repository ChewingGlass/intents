// A refused plan retries in the background. React Query shows a query that failed with no data as
// pending while it fetches again, so the bar would switch between the refusal and "Preparing the
// preview…" on each retry. The hook keeps the refusal of the same key until the retry answers.

import type { UseQueryResult } from "@tanstack/react-query";
import { useRef } from "react";

export interface Refusal {
  key: string;
  error: unknown;
}

/// The refusal of `key` that the page shows: the current error, or the last error of `key` while a
/// retry runs. `null` once the query answers, and for another key.
export function useKeptRefusal(query: UseQueryResult<unknown>, key: string): Refusal | null {
  const last = useRef<Refusal | null>(null);
  if (query.isError) last.current = { key, error: query.error };
  if (query.isSuccess) last.current = null;

  return query.isError || (query.isPending && last.current?.key === key) ? last.current : null;
}
