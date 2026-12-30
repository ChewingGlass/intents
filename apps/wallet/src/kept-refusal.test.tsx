// @vitest-environment jsdom

import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";

import { useKeptRefusal } from "@/kept-refusal";

afterEach(cleanup);

const RETRY_MS = 50;

/// Each render records what the bar would show: the refusal, or nothing while it plans.
function Probe(props: { seen: string[]; answers: (attempt: number) => string | Error }) {
  const query = useQuery({
    queryKey: ["plan"],
    queryFn: async () => {
      attempts += 1;
      await new Promise((resolve) => setTimeout(resolve, 10));
      const answer = props.answers(attempts);
      if (answer instanceof Error) throw answer;
      return answer;
    },
    retry: false,
    refetchInterval: ({ state }) => (state.status === "error" ? RETRY_MS : false),
  });
  const refusal = useKeptRefusal(query, "plan");
  props.seen.push(refusal === null ? (query.data ?? "planning") : String(refusal.error));

  return null;
}

let attempts = 0;

const shown = async (answers: (attempt: number) => string | Error) => {
  attempts = 0;
  const seen: string[] = [];
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Probe seen={seen} answers={answers} />
    </QueryClientProvider>
  );
  await new Promise((resolve) => setTimeout(resolve, RETRY_MS * 4));

  return seen;
};

it("keeps a refusal on screen while its retry runs", async () => {
  const seen = await shown(() => new Error("refused"));

  expect(attempts).toBeGreaterThan(1);
  expect(seen.slice(seen.indexOf("Error: refused"))).not.toContain("planning");
});

it("replaces the refusal when a retry answers", async () => {
  const seen = await shown((attempt) => (attempt === 1 ? new Error("refused") : "ready"));

  expect(seen.at(-1)).toBe("ready");
});
