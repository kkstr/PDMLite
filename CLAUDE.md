# PDMLite

A personal, SOLIDWORKS PDM-style vault: a Rust server on Linux, with a Windows helper and a SOLIDWORKS add-in. The owner,
k, is an automotive mechanical design engineer who uses PDM daily, so PDM and CAD terms need no explaining, but software
choices do.

## Where it stands (2026-12-24)

- All five build steps have a first version, and so has the vault folder in File Explorer. `docs/next-steps.md` lists what
  is left.
- **The vault runs on the Dell** and holds only test files, because backups are not connected. The one in WSL was deleted on
  2026-12-24. WSL stays for building and testing.
- k's add-in has to be installed from the same commit as the Dell's server. VaultServer's `pdmlite/README.md` records that
  commit. k still has to try the Explorer folder and renaming.

## Code and tests

Rust is in `crates/` (`crates/README.md` says what each crate does), the C# add-in in `addin/`, and the Linux installer and
timed backups in `deploy/`.

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

- The core must work on Linux, where it is deployed. For each pull request GitHub Actions checks it on Linux, runs
  Clippy and the helper's tests on Windows, and runs `deploy/test.sh`.
- **Never run `deploy/test.sh` anywhere else.** It wipes the vault.
- The add-in is C# 5, built by the compiler in Windows. After changing it, run `cargo build`, then `addin/test/run.ps1`,
  which tests it in a hidden SOLIDWORKS with a temporary vault and new files. `-Suite edges` runs only the unusual cases, and
  part of a case's name only that one, which takes seconds instead of minutes.
- That test needs SOLIDWORKS closed. Check or ask k first, and never close it yourself.
- `pdm-helper` and `pdm-explorer` work on the same files at the same time. Change a file's read-only setting only through
  `working`, which has them take turns.

## Where this fits

PDMLite is the product, and one of three repositories. [VaultServer](https://github.com/kkstr/VaultServer) is about the Dell
that runs the server, and [VaultAssist](https://github.com/kkstr/VaultAssist) about the Raspberry Pi that will watch it.
How they work together, and the rules for every machine, are in VaultServer's `docs/ecosystem.md`. On the main PC, a copy of
it is the `CLAUDE.md` in the folder above this one.

- **What belongs here:** anything that someone else installing PDMLite would need. Addresses, set-up and services of k's own
  machines go in the other two.
- **Two machines run this code:** `vault`, `server`, `pdm` and `deploy/` are for Linux (the Dell), and
  `helper`, `working` and `addin/` for Windows. A change to the API touches both, so change and test both sides together.
- **The others rely on** `deploy/install.sh` and its options, `/etc/pdmlite.conf`, port 7300, `/health` answering without a
  key, read-only keys and the backup jobs. VaultServer also installs one pinned commit. When you change one of these, say
  in the pull request what has to change there.

## Read first

- @docs/decisions.md: what k has decided and what is still open.
- `docs/spec.md`: the draft spec, including behaviour, architecture and build order. Read it before designing or writing
  code.
- `docs/architecture.md`: flow charts of the build stages, the hardware and software, and check-in.
- `docs/next-steps.md`: what is left, known limits, and the designs behind the server and renaming.

## Working rules

- The spec is a draft. Don't present a proposal as k's decision, and ask k before building something that depends on an open
  question.
- When k decides something, record it in `docs/decisions.md` and update the spec in the same change. This file and `docs/`
  are how Claude in VS Code and Claude in the claude.ai project share context, because neither can be relied on to see the
  other's conversations.
- Test only on new parts or throwaway copies of CAD files. The student version watermarks every file it saves, permanently,
  and the vault has no backup yet.
- Anything that opens or edits a SOLIDWORKS file runs on Windows. The Linux server treats those files as opaque.

## Keep out of the repository

- Anyone else's documents, CAD files, or server and vault names. The PDM manuals used as background stay out too. Describe
  an idea on its own merits, not where it came from.
- Licence keys (including the SOLIDWORKS Document Manager key), passwords, access keys and vault data.
