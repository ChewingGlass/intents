import { afterEach, describe, expect, it, vi } from "vitest";
import { z } from "zod";

import { call, ServiceError } from "#/service";

const answering = (status: number, body: string) =>
  vi.stubGlobal("fetch", async () => new Response(body, { status }));

const refusal = (base: string) =>
  call(base, "/v1/x", z.object({ ok: z.literal(true) })).catch((error: unknown) => error);

afterEach(() => vi.unstubAllGlobals());

describe("a call to the service", () => {
  it("parses the answer with the route's schema", async () => {
    answering(200, JSON.stringify({ ok: true, extra: 1 }));

    await expect(call("", "/v1/x", z.object({ ok: z.literal(true) }))).resolves.toEqual({
      ok: true,
    });
  });

  it("throws the service's refusal with its code", async () => {
    answering(
      422,
      JSON.stringify({ error: { code: "previewExpired", message: "gone", details: null } })
    );

    const refused = await refusal("");
    expect(refused).toBeInstanceOf(ServiceError);
    expect(refused).toMatchObject({ status: 422, code: "previewExpired", message: "gone" });
  });

  it("refuses an error status whose body is not a refusal", async () => {
    answering(404, "");

    expect(await refusal("")).toMatchObject({ status: 404, code: "unreadableAnswer" });
  });

  it("refuses a success whose body does not match the route", async () => {
    answering(200, JSON.stringify({ error: { code: "plan", message: "no" } }));

    expect(await refusal("")).toMatchObject({ status: 200, code: "unreadableAnswer" });
  });
});
