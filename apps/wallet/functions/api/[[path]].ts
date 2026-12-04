// Cloudflare Pages forwards `/api/*` to the intents service, so the wallet calls only its own
// origin and the service needs no CORS policy. `SERVICE_ORIGIN` is the service's Cloud Run URL,
// set as a variable of the Pages project.

interface Context {
  request: Request;
  env: { SERVICE_ORIGIN?: string };
}

export async function onRequest(context: Context): Promise<Response> {
  const origin = context.env.SERVICE_ORIGIN;
  if (origin === undefined) return new Response("SERVICE_ORIGIN is not set", { status: 500 });

  const url = new URL(context.request.url);
  const target = new URL(`${url.pathname.replace(/^\/api/, "")}${url.search}`, origin);

  return fetch(new Request(target, context.request));
}
