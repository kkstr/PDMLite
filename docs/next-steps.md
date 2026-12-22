# Next steps: design proposals

> **Status:** k agreed to all five suggestions on 2026-12-22, and they are recorded in [decisions.md](decisions.md). The
> designs below are still Claude's proposals.

## Renaming needs SOLIDWORKS

An assembly file stores the file names of its parts inside itself. If the vault alone renamed `Bracket.SLDPRT`, every
assembly using it would open with a missing part. The server can't fix that, because it treats CAD files as opaque.

1. The add-in renames the part and updates the current assemblies through SOLIDWORKS, checking them in as new versions.
2. Each recorded reference also stores the name the part had at that time. Fetching an old assembly then writes its
   parts under the names that assembly expects.

The second point needs a schema change, which existing vaults can take without loss, since no file has been renamed yet.

## Server (before the web page, build step 4)

**A first version is built**, because every later step needs it. See [crates](../crates/README.md#server). The
spec doesn't say when it should arrive. Its design is still open to change:

- One new crate that only turns web requests into calls on the `vault` library. All rules stay in the library.
- The API sits under `/api/v1/`. Uploads carry their checksum, which the library already checks.
- A key belongs to one computer and gives it its name, so a computer can't claim another's check-out. Only a hash of the
  key is stored. Keys are read-only or read-write, which also covers AI agents later.
- It listens only on the machine itself unless told otherwise. Tailscale can provide the encrypted connection.
- A retried check-in can't create a second version, because the first one let go of the check-out.
- The nightly backup and weekly damage check run on timers, and failures show on the web page.

## Still to do

- k installs the add-in and tries its menu and panel.
- Renaming, as described above.
- Install the server on k's Linux machine with [deploy](../deploy/README.md). It is built and tested, but not installed there.
- Later, when k wants it: connect the nightly backup, and pick a provider for the encrypted cloud copy.
- Try the add-in on nested assemblies, several configurations, virtual components and Toolbox parts.

## Known limits of the vault core

- Each backup is a full copy. Files that never change could be shared between backups on the same drive, but that also
  shares any damage. Worth deciding once the real size of the vault is known.
- Killing the program at any moment is tested. Cutting the power is not, and should be tried on the Dell before it holds
  real work.
