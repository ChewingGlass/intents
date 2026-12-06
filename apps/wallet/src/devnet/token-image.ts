// A token's image, from the `image` field of its metadata JSON. The minter chose the JSON's address,
// so the page fetches it with no credentials or referrer, and shows only an http or https image.

import type { TokenInfo } from "@sdp/intents-command/model/holdings";
import { useQuery } from "@tanstack/react-query";
import { z } from "zod";

const FETCH_TIMEOUT_MS = 8000;
const MetadataJson = z.object({ image: z.string() });

const isWebUrl = (text: string) => /^https?:\/\//.test(text);

async function metadataImage(uri: string): Promise<string | null> {
  const answer = await fetch(uri, {
    credentials: "omit",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(FETCH_TIMEOUT_MS),
  });
  if (!answer.ok) return null;

  const parsed = MetadataJson.safeParse(await answer.json());
  return parsed.success && isWebUrl(parsed.data.image) ? parsed.data.image : null;
}

/// The image to show for `token`, or `null` while it loads or when it has none. A published JSON
/// does not change, so each address is read once.
export function useTokenImage(token: Pick<TokenInfo, "uri" | "image">): string | null {
  const uri = token.uri !== undefined && isWebUrl(token.uri) ? token.uri : null;
  const fetched = useQuery({
    queryKey: ["token-image", uri],
    queryFn: () => (uri === null ? null : metadataImage(uri)),
    enabled: token.image === undefined && uri !== null,
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });

  return token.image ?? fetched.data ?? null;
}
