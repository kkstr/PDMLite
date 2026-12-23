# PDMLite

A personal, SOLIDWORKS PDM-style vault: a Rust server on Linux, with a Windows helper and a
SOLIDWORKS add-in. The owner, k, is an automotive mechanical design engineer who uses PDM daily,
so PDM and CAD terms need no explaining, but software choices do.

**Current stage: all five build steps have a first version, and the vault folder in File Explorer.** The server runs in WSL on
k's PC and the add-in is installed. k still has to try the Explorer folder and renaming. `docs/next-steps.md` lists what is left. The Rust code is in `crates/` (see `crates/README.md`): `vault` is the
core library, `pdm` the command line, `server` the server with its API and web page, `helper` the Windows helper for
the add-in and the Explorer folder, and `working` the rules for local copies that `pdm` and the helper share. The C# add-in is in `addin/`. The
first trial add-in, in `trial/solidworks-addin`, has done its job.

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

`deploy/` installs the server on Linux, with timed backups. GitHub Actions runs `deploy/test.sh`, which installs it for real,
loses the vault and restores it. It wipes the vault, so never run it anywhere else.

The add-in is C# 5, built by the compiler in Windows. After changing it, close SOLIDWORKS and run
`addin/test/run.ps1` (after `cargo build`), which tests it in a hidden SOLIDWORKS with throwaway files.

The core must work on Linux, where it will be deployed. GitHub Actions runs these on Linux for each pull request.

## Where this fits

PDMLite is the product, and one of three repositories. [VaultServer](https://github.com/kkstr/VaultServer) describes the Dell that
will run the server, and [VaultAssist](https://github.com/kkstr/VaultAssist) the Raspberry Pi that watches it. How they all work
together is in VaultServer's `docs/ecosystem.md`. On the main PC, a copy of it is the `CLAUDE.md` in the folder above this one.

- **What belongs here:** anything that someone else installing PDMLite would need. Addresses, set-up and services of k's own
  machines go in the other two.
- **This repository runs on two machines:** `vault`, `server`, `pdm` and `deploy/` on the Dell, and `helper`, `working` and `addin/`
  on the main PC. A change to the API touches both, so change and test both sides together.
- **The others rely on** `deploy/install.sh` and its options, `/etc/pdmlite.conf`, port 7300, `/health` answering without a key,
  read-only keys and the backup jobs. When you change one of these, say in the pull request what has to change there.

## What to build next

`docs/next-steps.md` has the details. This is the suggested order, not k's decision:

1. k tries the add-in's panel and menu, the Explorer folder and renaming, on copies. Fix what turns up.
2. Install on the Dell with a throwaway vault. The steps are in VaultServer, and faults in the installer are fixed here. Check that the
   server comes back after a restart when it listens on the Tailscale address, because its service doesn't wait for Tailscale.
3. Move the vault from WSL to the Dell by backup and restore.
4. Connect backups, once k says so.
5. Try nested assemblies, several configurations, virtual components and Toolbox parts.
6. Give AI agents a read-only way in, through the API. Start with what the API already offers.

## Read first

- @docs/decisions.md: what k has decided and what is still open.
- `docs/spec.md`: the draft spec, including behaviour, architecture and build order. Read it before
  designing or writing code.
- `docs/architecture.md`: flow charts of the build stages, the hardware and software, and check-in.
- `docs/next-steps.md`: proposals for the server and for renaming.

## Working rules

- The spec is a draft. Don't present a proposal as k's decision, and ask k before building
  something that depends on an open question.
- When k decides something, record it in `docs/decisions.md` and update the spec in the same change.
  This file and `docs/` are how Claude in VS Code and Claude in the claude.ai project share
  context, because neither can be relied on to see the other's conversations.
- Follow the spec's build order. The SOLIDWORKS properties trial comes first because it is the
  biggest risk, and it needs a Windows PC with SOLIDWORKS.
- Test only on copies of CAD files until backup and restore has passed its automated test.
- Anything that opens or edits a SOLIDWORKS file runs on Windows. The Linux server treats those
  files as opaque.

## Keep out of the repository

- Any employer's or other company's documents, CAD files, or company, server and vault names. The
  PDM manuals and guideline used as background stay in the claude.ai project.
- Licence keys (including the SOLIDWORKS Document Manager key), passwords, access keys and vault data.
