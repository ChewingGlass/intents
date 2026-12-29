# chewing.glass

The definitions of the organization `chewing.glass`. A person edits some folders, and a tool writes
the others. Do not edit a folder that a tool writes. The checks refuse a hand edit there.

## Folders that a person edits

- `programs/<program>/program.json`: the implementations of a protocol, and the IDLs that they read.
  A program folder holds only its program file and the files that it includes.
- `interfaces/<theme>.json`: the interfaces of one theme.
- `circuits/`: the circuit documents. A circuit has no source file, so a person writes it.
- `retired.json`: the documents that left the tree. It stays at the top of the organization folder.

## Folders that a tool writes

| Folder | Tool | Command |
| :-- | :-- | :-- |
| `compiled/interfaces/`, `compiled/implementations/` | the compiler | `cargo run -q -p intents-cli -- compile` |
| `versions.lock.json` | the compiler | `cargo run -q -p intents-cli -- compile` |
| `idls/fetched/<idl>/` | the IDL refresh | `node scripts/refresh-idls.mjs` |
| `idls/built/<idl>/` | the IDL build, then the IDL refresh | `cd programs && cargo run -q -p intents-idl`, then `node scripts/refresh-idls.mjs` |

`compiled/` holds a snapshot of each document that the sources resolve to. `versions.lock.json`
stays at the top of the organization folder. It holds the version and the SHA-256 of each head.

`idls/fetched/<idl>/` holds an IDL from outside this repository: `upstream.json` as fetched, the
converted `idl.json` or `tree.json` when the program files read a converted form, and
`source.json`. `source.json` records where the IDL comes from, the SHA-256 of each file, and the
conversion. When an IDL needs `anchor idl convert`, the refresh names the folder, and a person runs
the conversion. `idls/built/<idl>/` holds the IDL of a program of this repository as `idl.json`, and its
`source.json`. Each folder has the name that the program files give the IDL in `idls`.

## Checks

- `cargo run -q -p intents-cli -- lint` and `cargo run -q -p intents-cli -- compile --check` fail
  when a file of `compiled/` or `versions.lock.json` is not what the compiler writes.
- `node scripts/refresh-idls.mjs --check` fails when a file of `idls/` does not have the SHA-256
  that its `source.json` records.
