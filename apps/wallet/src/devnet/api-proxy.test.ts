import { afterEach, describe, expect, it, vi } from "vitest";

// biome-ignore lint/style/noRestrictedImports: The Pages function is outside the app source alias.
import { onRequest } from "../../functions/api/[[path]]";

const SERVICE_ORIGIN = "https://service.example";
const env = { SERVICE_ORIGIN };

function request(path: string, init?: RequestInit): Request {
  return new Request(`https://wallet.example${path}`, init);
}

afterEach(() => vi.unstubAllGlobals());

describe("the wallet API proxy", () => {
  it("only sends API data from the configured origin", async () => {
    const upstream = vi
      .fn()
      .mockResolvedValue(
        Response.json({ values: [1, 2] }, { headers: { "set-cookie": "unexpected=value" } })
      );
    vi.stubGlobal("fetch", upstream);

    const response = await onRequest({
      request: request("/api/v1/reads?q=1", {
        headers: { cookie: "wallet=1", authorization: "secret" },
      }),
      env,
    });

    expect(upstream).toHaveBeenCalledWith(new URL(`${SERVICE_ORIGIN}/v1/reads?q=1`), {
      method: "GET",
      headers: { accept: "application/json" },
      body: null,
      redirect: "manual",
    });
    expect(response.headers.get("set-cookie")).toBeNull();
    expect(response.headers.get("content-type")).toMatch(/^application\/json/);
    expect(response.headers.get("x-content-type-options")).toBe("nosniff");
    expect(response.headers.get("content-security-policy")).toContain("sandbox");
    expect(await response.json()).toEqual({ values: [1, 2] });
  });

  it.each([
    Response.redirect("https://elsewhere.example", 302),
    new Response("unavailable", { headers: { "content-type": "text/html" } }),
    new Response("invalid JSON", { headers: { "content-type": "application/json" } }),
  ])("rejects redirect and non-JSON responses", async (upstream) => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(upstream));

    const response = await onRequest({ request: request("/api/v1/reads"), env });
    expect(response.status).toBe(502);
    expect(response.headers.get("location")).toBeNull();
    expect(response.headers.get("x-content-type-options")).toBe("nosniff");
  });

  it.each(["/api//other.example/v1", "/api/v1/%2fother.example", "/api/v1/%5cother.example"])(
    "rejects a path outside the API grammar",
    async (path) => {
      const upstream = vi.fn();
      vi.stubGlobal("fetch", upstream);

      const response = await onRequest({ request: request(path), env });
      expect(response.status).toBe(404);
      expect(upstream).not.toHaveBeenCalled();
    }
  );
});
