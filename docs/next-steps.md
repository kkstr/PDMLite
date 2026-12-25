# Next steps: design proposals

> **Status:** k agreed to all five suggestions on 2026-12-22, and they are recorded in [decisions.md](decisions.md). The
> designs below are still Claude's proposals.

## Renaming needs SOLIDWORKS

**Built.** An assembly file stores the paths of its parts inside itself. If the vault alone renamed `Bracket.SLDPRT`, every
assembly using it would open with a missing part, and the server can't fix that, because it treats CAD files as opaque.

1. The helper gets fresh copies of every file whose latest version uses the renamed one.
2. SOLIDWORKS changes the paths in those copies, and the add-in reads them back to check.
3. The server takes the new name and folder and all the new versions in one step. If anything changed meanwhile, it
   refuses and nothing has happened.
4. The copies in the vault folder follow, and files that were open are opened again.

Each recorded reference also stores the name the part had at that time, so an old assembly comes with the names it expects.

Known limits:

- An assembly that isn't in the vault, and isn't open, isn't updated.
- A file that is used inside a virtual subassembly can't be renamed or moved. SOLIDWORKS doesn't change the paths in there, so it
  is refused, and the message says to save that component as a file of its own first. An assembly whose last check-in was
  before 2026-12-25 may use such a file without the vault knowing. Checking it in again records it.
- A part that was made in an assembly stops following it when that assembly is renamed. The part keeps its shape.

## Server (before the web page, build step 4)

**A first version is built**, because every later step needs it. See [crates](../crates/README.md#server). The
spec doesn't say when it should arrive. Its design is still open to change:

- One new crate that only turns web requests into calls on the `vault` library. All rules stay in the library.
- The API sits under `/api/v1/`. Uploads carry their checksum, which the library already checks.
- A key belongs to one computer and gives it its name, so a computer can't claim another's check-out. Only a hash of the
  key is stored. Keys are read-only or read-write, which also covers AI agents later.
- A computer can get its key by signing in with the owner's username and password, which k asked for, for testing.
- It listens only on the machine itself unless told otherwise. Tailscale can provide the encrypted connection.
- A retried check-in can't create a second version, because the first one let go of the check-out.
- The nightly backup and weekly damage check run on timers, and failures show on the web page.

## Still to do

This is the suggested order, not k's decision.

1. k tries the add-in's menu and panel, the vault folder in File Explorer, and renaming and moving, on copies. Fix what
   turns up.
2. Keep the add-in and the server on the Dell at the same commit, with a vault folder of its own on the PC. The server
   steps are in [VaultServer](https://github.com/kkstr/VaultServer), and faults in the installer are fixed here.
3. Later, when k wants it: connect the nightly backup, and pick a provider for the encrypted cloud copy.
4. Sort out the questions that testing nested assemblies, virtual components and Toolbox parts left, listed in
   [decisions.md](decisions.md#questions-from-testing). The tests are in `addin/test/Nested.cs`.
5. Give AI agents a read-only way in, through the API. Start with what the API already offers.

## Known faults

- The Windows test `files_are_listed_first_and_downloaded_when_opened` is flaky: "Access is denied".

## Known limits of the vault core

- Each backup is a full copy. Files that never change could be shared between backups on the same drive, but that also
  shares any damage. Worth deciding once the real size of the vault is known.
- Killing the program at any moment is tested. Cutting the power is not, and should be tried on the Dell before it holds
  real work.
