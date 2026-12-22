# Vault core and command line

Build step 2 of the [spec](../docs/spec.md#build-order). There is no server yet: `pdm` works on the vault folder directly.

- `vault` is the library. The rules are in `vault.rs`, all SQL is in `db.rs`, and file contents are handled in `store.rs`.
- `pdm` is the command line. `working.rs` looks after the working folder, and later moves to the Windows helper.

## Try it

Use copies of files, not originals. In PowerShell, from the repository folder:

```powershell
cargo install --path crates/pdm
$env:PDM_VAULT = "C:\PDMLite\vault"
pdm init

pdm add Bracket.SLDPRT -m "First version"
pdm add Frame.SLDASM --uses "Bracket.SLDPRT*4"

pdm checkout Bracket.SLDPRT
pdm checkin Bracket.SLDPRT -m "Thicker flange"

pdm history Bracket.SLDPRT
pdm where-used Bracket.SLDPRT --version 1
pdm get Frame.SLDASM --version 1 --with-references --to C:\PDMLite\old
pdm backup D:\backups\2026-12-22
```

`pdm help` lists every command.

- References are typed by hand with `--uses` until the SOLIDWORKS add-in can read them.
- The version recorded for a reference is the one lying beside the assembly, not simply the latest. If that copy has
  changes that aren't in the vault, the check-in is refused.
- If the last version had references, a check-in must state them again, or say `--uses-nothing`.
- Deleting only hides a file: `pdm recover` brings it back. Until then its name stays taken. A file can't be deleted
  while the latest version of something else uses it.
- Files are read-only unless checked out, and local changes that aren't in the vault are never overwritten.

## Vault folder

| Path | Holds |
| --- | --- |
| `vault.db` | SQLite database: files, versions, references, check-outs and the change log |
| `objects/ab/ab12…` | File contents, named by SHA-256 |
| `incoming/` | Uploads in progress. Anything left here after a crash is unused |

Don't copy this folder by hand while it is in use. Use `pdm backup`, which can run at any time.

## Backup and restore

```powershell
pdm backup D:\backups\2026-12-22
pdm --vault C:\PDMLite\restored restore D:\backups\2026-12-22
```

Both need a new folder, and it only appears once the copy is complete and every file in it has been checked. Each
backup is a full copy, so old ones have to be removed by hand.

`pdm verify` re-reads every stored file. If it reports one as damaged or missing, copy the file with the same name from
the `objects` folder of an earlier backup. Backups stop with an error until that is done, rather than copy the damage.
