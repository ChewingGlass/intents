# Agent notes

## Which checks to run

- `node scripts/ship.mjs --only check` runs every routine check. It takes about 40 seconds
  with warm target dirs.
- `cargo kani -p registry -Z stubbing` takes several minutes. CI runs every Kani harness (the `kani`
  job), and ship does not. Run Kani locally only when a change touches the code that a harness
  verifies: the registry's verify code, the renderer, the Vector passthrough
  (`cargo kani -p intents-vector-text` from the repository root) or the Ed25519 owner signature
  check (`cargo kani -p text-ed25519 -Z stubbing` from `programs`). Run it once, on the final
  commit of the change.
- A commit that only removes code needs only the checks of the code it touches.
- Run `pnpm install --frozen-lockfile` in a new worktree, and in the main checkout after a change
  adds a package. Ship's check fails with `tsc: not found` without it.
