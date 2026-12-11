# Agent notes

## Which checks to run

- `node scripts/ship.mjs --only check` runs every routine check. It takes about 40 seconds
  with warm target dirs.
- `cargo kani -p bunker -Z stubbing` takes about 7 minutes. CI runs every Kani harness (the `kani`
  job), and ship does not. Run Kani locally only when a change touches the code that a harness
  verifies: the owner signature check in the bunker, or the registry's verify code. Run it once, on
  the final commit of the change.
- A commit that only removes code needs only the checks of the code it touches.
- Run `pnpm install --frozen-lockfile` in a new worktree, and in the main checkout after a change
  adds a package. Ship's check fails with `tsc: not found` without it.
