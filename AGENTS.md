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

## Definitions

- The sources of `definitions/` are `<organization>/programs/<program>/program.json` and
  `<organization>/interfaces/<theme>.json`. The files at the document places are snapshots. Edit a
  source, then run `cargo run -q -p intents-cli -- compile`. Lint fails on a snapshot that is not
  current.
- A new protocol starts with `intents init <idl> --program programs/<program>/program.json`, which
  writes a short entry for each instruction. There is no tool that moves an explicit recipe to the
  short form.
- `scripts/refresh-idls.mjs` refetches the vendored IDLs. The daily `definitions-refresh` workflow
  runs it.

## Deploys

- The registry deploy of the current spec version needs fresh registry state, such as a devnet
  wipe. Earlier builds stored documents with another layout under the same version byte.
- `the_document_layouts_are_pinned_with_the_spec_version` fails on a document layout change. Bump
  `SPEC_VERSION` or plan another wipe, then update the pin.
