// The local wallet and the Jupiter wrapper run only beside a local surfnet. The hosted registry
// answers their paths with a JSON error, so each call fails with a message and not with HTML.

export function onRequest(): Response {
  return Response.json(
    { error: { code: "localOnly", message: "The hosted registry has no local wallet or adapter" } },
    {
      status: 501,
      headers: { "cache-control": "no-store", "x-content-type-options": "nosniff" },
    }
  );
}
