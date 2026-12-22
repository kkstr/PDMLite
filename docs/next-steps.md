# Next steps: design proposals

> **Status: proposals by Claude, 2026-12-22, waiting for k's review.** Nothing here is decided. It covers what comes
> after the vault core, so that k's answers can be turned into code quickly. Decisions go in [decisions.md](decisions.md).

## What k needs to answer

| # | Question | Suggestion | Blocks |
| --- | --- | --- | --- |
| 1 | Four states, or a review step as well? | Four states. A review step for one person is one more click with nobody new looking. | Workflow |
| 2 | Generate part numbers, and in what format? | A plain running number such as `P-00001`, with no meaning built in, so it never has to change. | Data cards |
| 3 | Can an assembly be released while a part it uses is still In Work? | No. Refuse, and list the parts to release first. | Workflow |
| 4 | Does the vault have folders, or one flat list with search? | Folders, for browsing only. Names stay unique across the vault. | Folders, web page |
| 5 | Is it fine for renaming to wait for the add-in? | Yes, for the reason below. | Rename |

## Renaming needs SOLIDWORKS

An assembly file stores the file names of its parts inside itself. If the vault alone renamed `Bracket.SLDPRT`, every
assembly using it would open with a missing part. The server can't fix that, because it treats CAD files as opaque.

1. The add-in renames the part and updates the current assemblies through SOLIDWORKS, checking them in as new versions.
2. Each recorded reference also stores the name the part had at that time. Fetching an old assembly then writes its
   parts under the names that assembly expects.

The second point needs a schema change, which existing vaults can take without loss, since no file has been renamed yet.

## Workflow and revisions (build step 3)

The states and arrows are the ones in the [spec](spec.md#workflow-and-revisions). In the vault:

- **State** belongs to the file, and is changed only by a named action such as `release`, never set directly.
- **A revision** is a permanent record that points to one exact version: file, revision number, version, date and who
  checked it. A minor edit adds a second record with the same revision number and a newer version, so both stay visible.
- **Check-out** is allowed only in In Work and Minor Edit. Changing state is refused while a file is checked out.
- **Deleting** is refused for a file that has ever been released. It becomes Obsolete instead.
- Every change of state goes in the change log, which is what a later ERP connector would read.

The arrows go in one table in the code, and a test tries every action in every state, so that nothing is allowed by
accident. Adding a review step later would add one state and two arrows.

## Data cards (build step 3)

- Values are stored with each version, so an old version shows the card it had at the time.
- The add-in reads them from the file at check-in. Until then the command line sets them.
- Revision, state, Checked By and release date come from the vault. They are shown on the card but can't be set there.
- A drawing shows the card of the part it references, rather than a copy that could go out of date.

## Server (before the web page, build step 4)

**A first version is built**, because it is needed whatever k answers above. See [crates](../crates/README.md#server). The
spec doesn't say when it should arrive. Its design is still open to change:

- One new crate that only turns web requests into calls on the `vault` library. All rules stay in the library.
- The API sits under `/api/v1/`. Uploads carry their checksum, which the library already checks.
- A key belongs to one computer and gives it its name, so a computer can't claim another's check-out. Only a hash of the
  key is stored. Keys are read-only or read-write, which also covers AI agents later.
- It listens only on the machine itself unless told otherwise. Tailscale can provide the encrypted connection.
- A retried check-in can't create a second version, because the first one let go of the check-out.
- Still to do: the nightly backup and a regular damage check on a timer, with failures shown on the web page.

## Known limits of the vault core

- Each backup is a full copy. Files that never change could be shared between backups on the same drive, but that also
  shares any damage. Worth deciding once the real size of the vault is known.
- Killing the program at any moment is tested. Cutting the power is not, and should be tried on the Dell before it holds
  real work.
