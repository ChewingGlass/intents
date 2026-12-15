import { VerifyError } from "#/error";
import { getMultipleAccounts, requestRpc } from "#/rpc";
import type { Account } from "#/types";

// biome-ignore lint/security/noSecrets: The value is mainnet's public genesis hash.
const MAINNET_GENESIS = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

// biome-ignore lint/security/noSecrets: The value is devnet's public genesis hash.
const DEVNET_GENESIS = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";

/// One endpoint on a loopback address or on devnet, or two independent endpoints.
export type SigningRpc = string | { readonly primary: string; readonly secondary: string };

export class SigningAccounts {
  readonly #rpc: SigningRpc;

  private constructor(rpc: SigningRpc) {
    this.#rpc = rpc;
  }

  static async open(source: SigningRpc): Promise<SigningAccounts> {
    if (typeof source === "string") {
      const url = rpcUrl(source);
      const cluster = await genesis(url.href);
      if (cluster === MAINNET_GENESIS) {
        throw new VerifyError(
          "rpcSources",
          "mainnet signing requires two independent RPC providers"
        );
      }

      if (!isLoopback(url) && cluster !== DEVNET_GENESIS) {
        throw new VerifyError(
          "rpcSources",
          "one remote signing RPC provider must serve devnet, or signing requires two providers"
        );
      }

      return new SigningAccounts(url.href);
    }

    const primary = rpcUrl(source.primary);
    const secondary = rpcUrl(source.secondary);
    if (hostname(primary) === hostname(secondary)) {
      throw new VerifyError("rpcSources", "the signing RPC providers must use different hosts");
    }

    const [first, second] = await Promise.all([genesis(primary.href), genesis(secondary.href)]);
    if (first !== second) {
      throw new VerifyError("rpcMismatch", "the signing RPC providers serve different clusters");
    }

    return new SigningAccounts({ primary: primary.href, secondary: secondary.href });
  }

  async read(addresses: string[]): Promise<(Account | null)[]> {
    if (typeof this.#rpc === "string")
      return getMultipleAccounts(this.#rpc, addresses, "confirmed");

    const [primary, secondary] = await Promise.all([
      getMultipleAccounts(this.#rpc.primary, addresses, "confirmed"),
      getMultipleAccounts(this.#rpc.secondary, addresses, "confirmed"),
    ]).catch(() => {
      throw new VerifyError("rpc", "a signing RPC provider failed to read the requested accounts");
    });

    const mismatch = addresses.find((_, index) => !equal(primary[index], secondary[index]));
    if (mismatch !== undefined) {
      throw new VerifyError("rpcMismatch", `the signing RPC providers disagree on ${mismatch}`);
    }

    return primary;
  }
}

function hostname(url: URL): string {
  return url.hostname.replace(/\.$/, "");
}

function isLoopback(url: URL): boolean {
  return ["localhost", "127.0.0.1", "[::1]"].includes(hostname(url));
}

function rpcUrl(source: string): URL {
  let url: URL;
  try {
    url = new URL(source, globalThis.location?.href);
  } catch {
    throw new VerifyError("rpcSources", "the signing RPC URL is invalid");
  }

  if (
    (url.protocol !== "https:" && !(url.protocol === "http:" && isLoopback(url))) ||
    url.username !== "" ||
    url.password !== "" ||
    url.hash !== ""
  ) {
    throw new VerifyError("rpcSources", "signing RPC URLs must use HTTPS or a loopback address");
  }

  return url;
}

async function genesis(rpc: string): Promise<string> {
  const answer: unknown = await requestRpc(rpc, "getGenesisHash", [])
    .then((response) => response.json())
    .catch(() => null);

  if (
    typeof answer !== "object" ||
    answer === null ||
    "error" in answer ||
    !("result" in answer) ||
    typeof answer.result !== "string" ||
    !/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(answer.result)
  ) {
    throw new VerifyError(
      "rpc",
      "a signing RPC provider failed to return its cluster genesis hash"
    );
  }

  return answer.result;
}

function equal(left: Account | null | undefined, right: Account | null | undefined): boolean {
  if (left === null || right === null) return left === null && right === null;

  return (
    left !== undefined &&
    right !== undefined &&
    left.owner === right.owner &&
    left.lamports === right.lamports &&
    left.data.length === right.data.length &&
    left.data.every((byte, index) => byte === right.data[index])
  );
}
