# Personal PDM server: first spec

> **Status: draft, waiting for k's review.** Copied on 2026-12-22 from the
> [review document](https://claude.ai/artifact/EWc7fQrxVPmVv5yYZTS2Ch), where k edits and comments.
> If that document changes, update this copy to match. What k has actually decided is in
> [decisions.md](decisions.md); everything else here is a proposal.

## Goal and scope

This is a brand new vault for one person that keeps the habits of SOLIDWORKS PDM and runs as a Rust server on Linux.

**In the first release:** check-in and check-out, version history, revisions, a short workflow, data cards, search, backup and restore, and a SOLIDWORKS add-in.

**Left out for now:** multi-person approvals, folder-by-folder permissions, replication, and migration from another vault. An ERP connection is also out, but the design leaves room for one.

### Proposed defaults

These are guesses for a one-person vault. Change any that don’t suit.

| Topic | Proposed |
| --- | --- |
| Workflow | Checked and approved before release. An administrator can change it |
| Accounts | Users in groups, the first an administrator; every record stores who did it |
| Check-in comment | Prompted for, can be left blank |
| Revisions | 0, 1, 2, set by the system |
| File names | No duplicates in the vault, enforced by the server |
| Deleting | Recoverable; destroying is a separate, confirmed step |

## How the vault behaves

### Workflow and revisions

Only a full release moves the revision on. A released file can't be checked out. This is the workflow a vault starts with.
An administrator can change it: add states, among them locked ones such as "For Approval", and say which groups may use a
transition. A change of state can carry a comment.

```mermaid
stateDiagram-v2
    state "In Work" as InWork
    state "Minor Edit" as MinorEdit
    InWork --> Checked: check
    Checked --> Approved: approve
    Approved --> Released: release, revision set
    Checked --> InWork: send back
    Approved --> InWork: send back
    Released --> InWork: start a new revision
    Released --> MinorEdit: small fix needed
    MinorEdit --> Released: done, same revision
    Released --> Obsolete: retire
    Obsolete --> Released: reinstate
```

The first release is revision 0, and each later full release adds one. A minor edit returns to Released on the same revision. Checked and Approved are locked, like Released.

Checking and approving each ask for initials and a date, which are kept with the vault's own note of who was signed in and
when. They are the card fields Checked By, Checked Date, Approved By and Approved Date. Only a change of state sets them, so
a file never needs checking out for that.

- Sending back, and starting a new revision, clear all four. A minor edit clears the checked pair, and finishing it asks for it
  again. The history keeps every earlier value.
- One user may both check and approve, unless an administrator forbids it for a transition.
- An assembly and its parts can be moved in one step, all or none.
- A release can bring new content along: the same files with the initials and dates written into them, so that their title
  blocks show them. It is stored as a new version, in the same step. Parents in that step use the new versions.
- A transition can have actions: save a PDF, STL, STEP or DXF, or run a macro that is a released file in the vault. The change
  of state leaves a job for each, and is never held up by one. A computer with SOLIDWORKS does the job on a copy and sends the
  result, which is kept with that version, in backups too.

### Files and versions

- Checking out reserves a file for one computer, so a desktop and a laptop can’t overwrite each other.
- Every check-in creates a new version, unless the user chooses to replace the latest one (k asked for this on
  2026-12-24). Earlier versions are never changed and can always be retrieved.
- Replacing keeps the version's number. It is refused if anything rests on that version: a release, a check or approval, a
  version of an assembly or drawing that uses it, or files made from it. The history says what was replaced, but that
  content can't be retrieved. The rules are Claude's proposal, in the
  [shared contract](admin-api.md#replacing-the-latest-version).
- Each version of an assembly or drawing records exactly which versions of its parts it used.
- Before check-in, the add-in warns about missing or never-added references.
- Renaming or moving a file keeps its history and its links. Assemblies and drawings store the full path of what they use,
  so SOLIDWORKS changes it in each of them, and they get a new version in the same step. All of it happens, or none.
- An old version of an assembly still comes with its parts under the names it expects. A name that a file gave up is
  never given to another file.

### Data cards

The starting fields are Document Number, Part Number, CAD Number, Part Name, Description, R&D Number, Drawn By, Date Drawn, Checked By, Checked Date, Approved By, Approved Date, Project Name, Project Number, Material, Heat Treatment, Surface Treatment, Weight, Watermark and Project Path.

- Material, Heat Treatment and Surface Treatment are edited in the part and shown on the card.
- Drawing cards fill themselves from the part card.
- Weight belongs to parts and assemblies and is read from the model, never typed. The vault works out Watermark (the state)
  and Project Path (the folder) and only shows them.
- Revision and state are controlled by the vault and can’t be typed in.
- Parts and assemblies get a running part number, such as `P-00001`, from the vault.
- An administrator can add variables, retire them, and require some before release.
- Each version also records the values of each of its configurations.

### File Explorer

k asked on 2026-12-23 for the vault in File Explorer, the way SOLIDWORKS PDM does it.

- It sits under This PC, where a network drive would, without a drive letter.
- The vault folder on the PC shows every file and folder in the vault. Contents are downloaded when a file is first opened.
- The Status column shows the state, who has the file checked out, and whether the local copy is old or changed.
- The right-click menu has the same actions as the add-in, plus getting the latest version.
- A local copy with changes that aren't in the vault is never replaced, moved or removed.
- A new file put into the vault folder is added to the vault and checked in by itself (k, 2026-12-24). The rules are
  Claude's proposal, in the [shared contract](admin-api.md#new-files-dropped-in-from-file-explorer).

## Architecture

The Linux server owns the files, history and rules. Anything that opens or edits a SOLIDWORKS file runs on the Windows computer.

| Part | Runs on | Job | Proposed technology |
| --- | --- | --- | --- |
| Vault server | Linux | Files, versions, locks, workflow, search, web page | Rust, one program run as a system service |
| Database | Linux, inside the server | History, cards, references | SQLite, which needs no separate database server |
| File store | Linux disk | File contents, named by checksum | Plain folders |
| Desktop helper | Windows | Upload, download and the rules for local copies | Rust |
| Vault folder | Windows | The vault in File Explorer, kept up to date in the background | Rust, on the Windows Cloud Files API |
| SOLIDWORKS add-in | Windows | Check-in, check-out and release buttons inside SOLIDWORKS | C#, thin, talks to the helper |

SQLite suits one user. If the vault later serves a team, moving to PostgreSQL would be the main change, so database code stays in one module.

### Robustness

- **Interrupted check-in:** the file is fully written and its checksum verified before the history records it. A power cut leaves an unused file, never a broken version. The same goes for a check-in that replaces a version: until the new content is stored and recorded, the old one stands.
- **Damage:** a scheduled check re-reads stored files against their checksums and reports any mismatch.
- **Backup:** one command makes a consistent copy of the database and files. A restore is only trusted once an automated test has performed one.
- **Server unreachable:** checked-out files stay editable locally and are checked in later.
- **Access:** a separate key per computer. A computer or browser gets its key by signing in with
  a user's username and password, or has one made for it with `pdm key-add`. The password is never stored, only a hash of
  it on the server. The server checks what the user's groups allow on every request. The server speaks plain HTTP, so another computer reaches it only over a VPN that encrypts the connection, never through an open router port. k's notes name Tailscale.

### Where it runs

Taken from k's home setup notes as the working plan. It is easy to change. The first stage ended on 2026-12-24: the vault in
WSL was deleted, and the Dell's is now the only one.

- **Start (over):** the server ran in WSL2, the Linux system inside Windows, on the main PC, beside SOLIDWORKS, the add-in and the desktop helper.
- **Now:** the server runs on an always-on Linux machine, so that restarts, sleep or gaming don't get in the way. It is a virtual machine on a small Proxmox cluster. A 12U open rack and mirrored SSDs are planned, with no NAS. The parts are in [the charts](architecture.md#server-hardware). Moving a vault to another machine is a backup followed by a restore, so the restore test in build step 2 also proves a move.
- **Working files:** CAD files are opened from the main PC's own SSD, never directly from the server. Check-in sends them to the vault.
- **Power:** a rack UPS is left out while testing, because the house has its own UPS. Check that it covers the server, switches over fast enough and can signal a low battery before the vault holds real work.
- **Setting it up:** the installer, damage check and timed backups are in [deploy](../deploy/README.md). k decided on 2026-12-23 that backups are connected later.
- **Backups:** nightly to a 2 TB USB drive, plus an encrypted cloud copy. Until they are connected, the vault is the only copy.

**Sharing the Dell:** k decided that the same machine also runs the automation and AI agents. Agents reach the vault only through its API, proposed with a read-only key to start. 16 GB of memory should be enough to start, and the Dell takes up to 128 GB.

Anyone who runs the server in WSL2 meets two limits. Background services [don't keep WSL running](https://learn.microsoft.com/en-us/windows/wsl/systemd), so Windows has to start the server and keep it alive. The vault's files should sit in [the Linux file system](https://learn.microsoft.com/en-us/windows/wsl/filesystems) for speed, not in a Windows folder.

### Room for an ERP later

No ERP code is written now. Four choices keep the door open:

- Every part has a permanent ID that is separate from its file name and part number.
- Parts have a spare field for an outside system’s ID.
- Releases and other changes are written to an ordered log that an ERP connector could read.
- A bill of materials can be produced from the recorded assembly references through a versioned API.

### Room for AI agents later

k's notes plan for AI agents on the same hardware. No agent code is written now. These rules, from the notes, would apply:

- Agents go through the versioned API with their own key, never straight to the files or database.
- Access starts read-only, and write access is added one action at a time.
- Released files stay read-only to agents, and deleting always needs k's approval.

The vault holds only k's own work: nobody else's files without written approval.

## Build order

1. **SOLIDWORKS trial.** A small Windows test reads and writes properties and lists an assembly’s references. Done when a real part, assembly and drawing survive the round trip. **Passed on 2026-12-22**, with files the trial made itself. The add-in and its steps are in [trial/solidworks-addin](../trial/solidworks-addin/README.md).
2. **Vault core.** Check-in, check-out, versions, references, backup and restore, driven from a command line. Done when a restored backup matches the original. Started before the trial result, as k asked. The code is in [crates](../crates/README.md).
3. **Workflow, revisions and data cards.** Done when a part can go through release, minor edit and new revision with the right numbers. **Built on 2026-12-22**, with card values typed in until the add-in reads them.
4. **Web page.** Browse, search and view history. **Built on 2026-12-22**, view-only: changes are made from the command line and, later, the add-in.
5. **SOLIDWORKS add-in.** Daily use without leaving SOLIDWORKS. **First version built on 2026-12-23**; its menu and panel still have to be tried by k. The add-in and its steps are in [addin](../addin/README.md).

Use copies of files until step 2 has passed its restore test.

## Main risk

Reading and writing SOLIDWORKS properties depends on tools the project doesn’t control. The SOLIDWORKS Document Manager API can do it without opening SOLIDWORKS, but its key is [only available to customers with an active subscription](https://support.hawkridgesys.com/hc/en-us/articles/16030304818445-Installing-and-Licensing-the-SOLIDWORKS-Document-Manager-API). The fallback is doing the same work through the add-in while SOLIDWORKS is open, which is slower. The trial in step 1 tests the add-in route first, because k uses the 2026 student version and a key for students is unconfirmed.

The student version brings three limits:

- **API access:** it is [reported as included](https://3dswym.3dexperience.3ds.com/question/solidworks-user-forum/api-in-student-version__xnCgrTuRqaCyCSOIs5A9Q), but only in a 2015 forum answer. The trial confirmed it on k's PC on 2026-12-22.
- **Watermark:** every file it saves is [permanently marked](https://www.javelin-tech.com/blog/2026/07/guide-to-educational-watermarks-in-solidworks-models/) as educational.
- **Terms:** the [student terms found](https://files.solidworks.com/eula/education/eulastudent_ENG.htm) allow personal learning only and run for 12 months. Keeping the vault in use after that needs another licence.

If the licence changes later, note that files from the Makers edition [can’t be opened with a commercial or academic licence](https://www.3ds.com/store/faq/makers). Whether that edition allows custom add-ins is not confirmed.

## Open questions

None at the moment. k's answers are in [decisions.md](decisions.md).
