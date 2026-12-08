// The hosted registry calls the service through the bunker wallet's proxy, so both origins forward
// the same paths with the same response policy.
// biome-ignore lint/style/noRestrictedImports: Pages bundles each project's own functions folder.
export { onRequest } from "../../../wallet/functions/api/[[path]]";
