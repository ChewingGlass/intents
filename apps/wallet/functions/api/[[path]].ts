interface Context {
  request: Request;
  env: { SERVICE_ORIGIN?: string };
}

const JSON_HEADERS = {
  "content-type": "application/json; charset=utf-8",
  "content-security-policy": "default-src 'none'; frame-ancestors 'none'; sandbox",
  "x-content-type-options": "nosniff",
  "cross-origin-resource-policy": "same-origin",
  "cache-control": "no-store",
};

const JSON_TYPE = /^application\/json(?:\s*;|$)/i;
const API_PATH = /^\/api(\/v1(?:\/[a-zA-Z0-9._~-]+)*)$/;

function error(status: number, message: string): Response {
  return Response.json({ error: { code: "apiProxy", message } }, { status, headers: JSON_HEADERS });
}

function serviceTarget(request: Request, origin: string): URL | null {
  const requestUrl = new URL(request.url);
  const path = API_PATH.exec(requestUrl.pathname)?.[1];
  if (path === undefined) return null;

  const target = new URL(origin);
  if (
    target.protocol !== "https:" ||
    target.pathname !== "/" ||
    target.username !== "" ||
    target.password !== "" ||
    target.search !== "" ||
    target.hash !== ""
  )
    throw new Error("Invalid service origin");

  target.pathname = path;
  target.search = requestUrl.search;
  return target;
}

export async function onRequest({ request, env }: Context): Promise<Response> {
  const { method } = request;
  if (method !== "GET" && method !== "POST") return error(405, "Unsupported API method");
  if (method === "POST" && !JSON_TYPE.test(request.headers.get("content-type") ?? ""))
    return error(415, "The API requires JSON");
  if (env.SERVICE_ORIGIN === undefined) return error(500, "SERVICE_ORIGIN is not set");

  try {
    const target = serviceTarget(request, env.SERVICE_ORIGIN);
    if (target === null) return error(404, "Unknown API path");

    const upstream = await fetch(target, {
      method,
      redirect: "manual",
      headers: {
        accept: "application/json",
        ...(method === "POST" ? { "content-type": "application/json" } : {}),
      },
      body: method === "POST" ? await request.text() : null,
    });

    if (upstream.status >= 300 && upstream.status < 400)
      return error(502, "The service redirected the request");
    if (!JSON_TYPE.test(upstream.headers.get("content-type") ?? ""))
      return error(502, "The service returned a non-JSON response");

    const data: unknown = await upstream.json();
    return Response.json(data, { status: upstream.status, headers: JSON_HEADERS });
  } catch {
    return error(502, "The service response is unavailable");
  }
}
