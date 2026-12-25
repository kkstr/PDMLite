# Decisions

What k has settled, and what is still open. Add new entries with a date, and move an open
question up to the decided table once k answers it. Nothing under "Open" or "Proposed" should be
treated as agreed.

## Decided by k

| Date | Decision | What it means for the build |
| --- | --- | --- |
| 2026-12-22 | The core is written in Rust and deploys as a Linux server. | Robustness is a stated requirement, not a nice-to-have. |
| 2026-12-22 | This is a brand new vault for k's personal use. | It doesn't replace or run alongside an existing PDM, so there is no migration. |
| 2026-12-22 | SOLIDWORKS will be the 2026 student version. k is currently enrolled. | Properties are read and written through SOLIDWORKS itself, because a Document Manager key for students is unconfirmed. Test only with new parts or throwaway copies, because student saves are watermarked permanently. |
| 2026-12-22 | No ERP connection for now, but make provisions for one. | Write no ERP code. Keep the four provisions under "Room for an ERP later" in the [spec](spec.md). |
| 2026-12-22 | The planned Dell runs the vault, k's automation and the AI agents together. | The vault must share memory and disk with them. Agents still reach it only through its API. |
| 2026-12-22 | Start the Rust code now. | The vault core (build step 2) goes ahead without waiting for the SOLIDWORKS trial result. The trial was run later the same day and passed. |
| 2026-12-24 | k's vault has a state Reference File, and new files start in it. | Set in that vault's workflow, not in the program: a new vault still starts with In Work. It can be checked out. Claude added the step from it to In Work, called Start Work. Files that were there kept their state. |
| 2026-12-24 | Faults are fixed and debt is paid back before more features are added. | Follows the review of the whole project that day. |
| 2026-12-24 | Open from vault shows the vault's folders, not a list of every file. | Search still looks through the whole vault. |
| 2026-12-24 | A file is checked and approved before it is released, in states of their own, with the initials and date of whoever does it. This replaces the decision of 2026-12-22 for four states and no review step. | Charted in the [spec](spec.md#workflow-and-revisions). Proposed by Claude: releasing is a step of its own after approval; finishing a minor edit goes straight back to Released with the checker's initials; sending back needs a comment; one user may do both steps. |
| 2026-12-22 | Part numbers are generated as a plain running number, such as `P-00001`. | The number carries no meaning and is never used twice. |
| 2026-12-22 | An assembly can't be released while a part it uses is still In Work. | The release is refused and lists the parts to sort out first. |
| 2026-12-22 | The vault has folders, for browsing only. | File names stay unique across the whole vault. |
| 2026-12-22 | Renaming waits for the SOLIDWORKS add-in. | Assemblies store their parts' file names, so SOLIDWORKS has to update them. See [next steps](next-steps.md#renaming-needs-solidworks). |
| 2026-12-23 | Backups can wait, but there must be a way to connect them. | The server installs without them. `install.sh --backups FOLDER` turns them on later. Until then the vault is the only copy, so k keeps copies of any CAD file that matters. |
| 2026-12-23 | The Dell and the Raspberry Pi each get their own repository, VaultServer and VaultAssist. | They hold the set-up and restore steps of those machines. Keeping the Rust server code here is Claude's proposal. |
| 2026-12-23 | The vault must be usable from Windows File Explorer, the way SOLIDWORKS PDM is. | The vault folder lists every file, downloads one when it is opened, and has the vault actions on the right-click menu. It sits under This PC, where a network drive would. |
| 2026-12-23 | The add-in's interface should be like SOLIDWORKS PDM's. | A panel with the assembly's files, their versions and states, a toolbar tab, and dialogs that list every file they touch. |
| 2026-12-23 | Renaming and moving update the assemblies that use the file, and keep references and history. | Done from SOLIDWORKS or File Explorer, because SOLIDWORKS has to change the paths inside the files. |
| 2026-12-23 | The Dell OptiPlex 5000 SFF and the TP-Link 16-port switch are bought. | The 5000 SFF replaces the planned OptiPlex 3070 Micro. VaultServer records an i5-12500T processor, 16 GB of memory and one 256 GB drive. |
| 2026-12-24 | Computers and the web page sign in with a username and password instead of a typed key, for testing purposes. | See [safety](spec.md#safety). The design is Claude's proposal. |
| 2026-12-24 | There is an administration application, like SOLIDWORKS PDM's, for the workflow, custom variables, users and user groups. It minimises to the system tray. | The server holds users, groups, variables and the workflow, and checks every right. See the [shared contract](admin-api.md). |
| 2026-12-24 | The vault is protected by a password outside SOLIDWORKS too, with one sign-in for everything, not one through SOLIDWORKS. | Signing in belongs to the Windows programs, and the add-in uses their sign-in. |
| 2026-12-24 | Folders can be made in the vault folder in File Explorer. | The server keeps folders, also empty ones. |
| 2026-12-24 | The data card's fields follow k's own property files, and weight is a variable of the part. | The first variables and the SOLIDWORKS properties they come from are in the [shared contract](admin-api.md). The lists in those files are imported into the vault and not kept in Git. |
| 2026-12-24 | At release, the initials and dates of who checked and approved are written into the SOLIDWORKS file, so that the title block shows them. | The released content is a new version, stored in the same step as the release, all or nothing. Proposed by Claude: the vault takes new content only as part of a release, made from the latest version by someone who may release it, and it can't check that only properties changed. An assembly built from the version before can still be released. |
| 2026-12-24 | A change of state can have actions that save files, such as STL, DXF and bend DXF for sheet parts, and PDF, or run a macro. | The server keeps a job for each and what it made, and a computer with SOLIDWORKS does the work. Proposed by Claude: a macro is itself a released file in the vault, named by version and checksum; a failed job is tried three times; exports are never replaced. |
| 2026-12-24 | The vault in WSL held only test data, and k had it and its server deleted. | The Dell's vault is the only one. Nothing is moved from WSL, which stays for building and testing. |
| 2026-12-24 | "there should also be an option to overwrite a previous version to cut down on version bloat" | A check-in can replace the latest version instead of adding one. How it works, and what it refuses, is Claude's proposal below. |
| 2026-12-25 | "one day is fine" | The content that a check-in replaced is removed from the server a day later. k was asked whether to keep it for 30 days instead. |
| 2026-12-25 | "fasteners should live in the vault and then use a custom library location that lives on the vault" | Parts from a Toolbox, and others outside the vault folder, are copied into it at check-in, and the assembly uses the copy. The files outside are never changed. How is Claude's proposal below. |
| 2026-12-25 | "split hardware into categories in the same way the ribbons are laid out, fasteners, misc etc instead of all hardware going to the same folder" | The folders are `Hardware\Bolts & Screws`, `Nuts & Washers`, `Misc Hardware`, `Bearings`, `Weldments` and `Gears`, the same that k's parts generator saves in. Which Toolbox folder goes where is Claude's proposal below. |

## Found out by testing

| Date | Result | What it means for the build |
| --- | --- | --- |
| 2026-12-22 | The SOLIDWORKS trial passed all 92 checks on k's PC: SOLIDWORKS 2026 (34.2.1), student licence. | A C# add-in loads in the student version. It can write, change and delete properties on parts, assemblies and drawings, and list the files they use. |
| 2026-12-22 | The trial's part, assembly and drawing went through check-in, backup and restore. | They came back byte-for-byte identical. |
| 2026-12-23 | The daily-use add-in's code passed 33 checks in a hidden SOLIDWORKS 2026 against a temporary vault. | Check-in, check-out, release and open from vault work on a part, an assembly with two instances and a drawing. The menu, panel and installer were not part of that test. |
| 2026-12-23 | The Explorer menu's actions passed the same hidden SOLIDWORKS test, on open and closed files. | Checking in a closed CAD file from Explorer reads its card. Starting SOLIDWORKS just for that was not part of the test. |
| 2026-12-23 | The new add-in's actions passed in a hidden SOLIDWORKS: an assembly checked in and released with its parts, and an open file reloaded with a newer version. | Get latest can replace files that are open. The panel, tab and dialogs were only looked at with sample data, outside SOLIDWORKS. |
| 2026-12-23 | SOLIDWORKS can change the path of a part inside a closed assembly, even before the part is at its new place. | A rename can be prepared in copies and stored all at once. Tried on two small assemblies only. |
| 2026-12-23 | Renaming and moving passed in a hidden SOLIDWORKS: a part and its drawing, used twice and mated in a released assembly inside another one, with everything open. | Mates, quantities, the drawing view, the state and the revision survive. Several configurations, virtual components and Toolbox parts were not part of it. |
| 2026-12-23 | Ubuntu Server 26.04.1 is installed on the Dell. | PDMLite wasn't installed on it then. It has been since 2026-12-24. |
| 2026-12-25 | SOLIDWORKS 2026 crashes when it reloads an outdated file that is open only because an assembly or drawing uses it. | Get latest did that. It opens such a file in a window of its own first, and closes that again. |
| 2026-12-25 | A part's configuration can have its own part number, revision and approval, and drawings show those first. | They are written into every configuration that has them, not only into the file. |
| 2026-12-25 | A part made or mirrored in its assembly lists that assembly as a file it uses. | Neither could be checked in first. The add-in no longer counts it as used. |
| 2026-12-25 | SOLIDWORKS only lists what a virtual subassembly uses while the assembly is open. | The add-in reads it from the open assembly at check-in. Before, the vault didn't record those parts, and another computer didn't get them. |
| 2026-12-25 | A component whose file is missing is left out of the mass without an error, at any level. | The add-in then keeps the weight it had, and says why. |
| 2026-12-25 | SOLIDWORKS keeps a new size of a library part in memory only. Saving the assembly doesn't save it, and the part counts as changed after a rebuild too. | The copy for the vault is made of what SOLIDWORKS has, not only of what is on the disk. |
| 2026-12-25 | An assembly with a copied part still marked as Toolbox's kept using the copy on this PC. | The swap that SOLIDWORKS' help describes wasn't seen. Clearing the mark is a precaution that rests on that help. |
| 2026-12-25 | Three levels of assemblies passed in a hidden SOLIDWORKS: states, release, get latest and renaming, with suppressed, lightweight, patterned and mirrored components and several configurations. | An installed Toolbox was not part of it: the tests use parts marked as Toolbox's. |
| 2026-12-24 | "Files that are put in the vault from file explore should be automatically uploaded and checked in to the vault." | `pdm-explorer` adds a new file that appears in the vault folder, into the folder it lies in, and leaves it checked in and read-only. The details are Claude's, below. |

## Open: waiting on k

### Questions from testing

Each says what happens now (2026-12-25). None of it is decided.

- **A drawing of a virtual component.** The vault records nothing that the drawing uses, so it can be released by itself, and
  another computer doesn't get the assembly with it. Should it count as using the assembly that holds the component?
- **A part made in an assembly.** The vault doesn't record which one. Should it show that somewhere?

## Proposed, not yet confirmed

These come from the draft [spec](spec.md) and stand as working assumptions until k reviews it:

- How files put into the vault folder are added (Claude's proposal, 2026-12-24), written out in the
  [shared contract](admin-api.md). In short: only what appears after this is switched on, and only when it is finished;
  what SOLIDWORKS has open is left to the add-in; a SOLIDWORKS file added this way is marked as unread and can't be
  checked, approved or released until it has been checked in from SOLIDWORKS; a name the vault has is left where it is;
  more than 100 files or 1 GB is asked about first; a tick box in Settings, ticked at first, switches it off.

- Details Claude chose while testing nested assemblies (2026-12-25): the files used by a virtual subassembly are recorded as used
  by the assembly that holds it. Renaming one of them is refused, because SOLIDWORKS can't change the path in there. The
  assembly that a part was made in isn't recorded. While parts are missing, the weight stays as it was instead of being refused.

- How parts from outside the vault folder are taken in (Claude's proposal, 2026-12-25):
  - A Toolbox part goes in the folder of its kind, told by the Toolbox folder it lies in. Studs count as bolts and screws. Pins, keys,
    all rings, seals, sprockets, pulleys, rivets, standoffs and whatever isn't recognised go in Misc Hardware. Other parts go beside the
    first file that uses them. The window shows the place and doesn't ask for another one.
  - It is the same part if its content is the same as a version in the vault or as the file the vault's copy was made from, which the copy
    remembers in the property `PDMLiteLibrary`. A Toolbox file that has changed since is the same if it was also first made at the same moment. Anything
    else with that name is refused.
  - A size that is used and that the vault's copy lacks is added by storing the library's file as its next version, if that has all
    the vault's sizes. It is refused if the vault's copy is released or can't be checked out. Sizes that aren't used are not added.
  - It is also refused if the vault's copy was checked in again since it was copied, because its changes would be lost. The copy notes
    in `PDMLiteLibrary` that it is untouched, and the next check-in takes that away. One from before this note counts as changed.
  - The copy loses its Toolbox mark. SOLIDWORKS' help says that it looks for Toolbox parts in the Toolbox folder first.
  - Everything in the check-in that uses the part is changed together. Refused: one user of it isn't checked out, it is used in a
    virtual component, or two different files have the name.
  - A Toolbox part that is checked in by itself is refused, because that would write into the Toolbox's file. Any other file
    outside the vault folder that is checked in by itself, not as part of another, is still stored as before.
- How a check-in replaces the latest version (Claude's proposal, 2026-12-24), written out in the
  [shared contract](admin-api.md#replacing-the-latest-version). In short: off unless ticked at that check-in; only the
  latest version, by whoever has the file checked out; the number stays and the history says what was replaced; refused if
  the version was released, checked or approved, is used by any version of another file, or had files made from it. That the old
  content is removed a day later is k's decision (2026-12-25), above.
- A new part or assembly ends up with one version (Claude's proposal, 2026-12-24): storing its part number in the file
  replaces version 1. This changes the choice of 2026-12-23 below, that it is stored twice.

- How users, groups, variables, the workflow and folders work (Claude's proposal, 2026-12-24), written out in the
  [shared contract](admin-api.md). In short: rights are the union of a user's groups; there is always an administrator who
  can sign in; users are disabled, never deleted; the workflow starts as the four states and six moves and can be changed,
  including a locked state for approval, which isn't used by default; variables and states that are no longer wanted are
  retired, not removed; comments on changes of state and the values of each configuration are recorded from now on, because
  they couldn't be added to history afterwards. This replaces the single owner login below.

- SQLite for the database, and plain folders for file contents named by checksum.
- A Rust helper on Windows, with a thin C# add-in inside SOLIDWORKS.
- From k's home setup notes (2026-12-22): the server starts in WSL2 on the main PC and moves to an always-on Linux mini
  PC when restarts, sleep or gaming get in the way (it now runs on the Dell, 2026-12-24). The notes cover k's wider home setup, not this vault by name, so
  this is a working plan that is easy to change.
- The rest of the server hardware, not called final by k: a second SSD mirrored inside the Dell, a deeper shelf for it and a
  12U open rack. No NAS for now. No rack UPS while testing.
- From k's home setup notes: nightly USB backup plus an encrypted cloud copy, Tailscale for remote
  access with no open router ports, and CAD files worked on from the main PC's SSD.
- AI agents later, through the API: read-only to start, released files always read-only, deletes need k's approval.
- Details Claude chose while building step 3 (2026-12-22): only parts and assemblies get a part number. A release needs
  every part to be Released, so Minor Edit and Obsolete also block it, and needs the exact versions used to have been
  released. A file that was ever released can't be deleted, only retired. A drawing with exactly one reference fills the
  blanks on its card from that part or assembly.
- The web page only views the vault (Claude's suggestion, 2026-12-22; k said to continue without choosing). Buttons such as
  Release can be added later.
- Details Claude chose for the add-in (2026-12-23): it writes Revision and Part Number into the file at check-in, using the
  revision the next release will give. Open from vault gets the latest version of everything, not the versions an old
  assembly recorded. The add-in starts the helper once for each action, so the add-in
  itself keeps nothing running in the background. The helper gives up after 4 seconds if it can't connect (10 until
  2026-12-25), and after a minute of silence from the server, with
  longer for the answer to a large upload, and never limits how long a transfer that is moving may take.
  A new part or assembly is stored twice, so that its part number is in the file and it isn't released with a
  blank title block. With a server that can't replace versions, that still makes version 2.
- Details Claude chose for File Explorer (2026-12-23): the entry under This PC leads to the real folder instead of using a
  drive letter, because SOLIDWORKS stores full paths and each file should have only one. It uses the Windows feature behind OneDrive's files on demand, so a small
  program, `pdm-explorer`, runs in the background from sign-in. The add-in's working folder became the vault folder, with the
  vault's folders in it. Vault files can't be renamed, moved or deleted in Explorer unless checked out. Downloaded files are
  never updated by themselves.
- Details Claude chose for the add-in's interface (2026-12-23): checking in an assembly offers its new and changed parts, and
  releasing one offers the parts that aren't released yet, all ticked. Checking out a single file asks nothing. Get latest
  reloads files that are open. The dialogs stay light even when SOLIDWORKS is dark.
- Details Claude chose for renaming and moving (2026-12-23): every file that uses the renamed one gets a new version, also when
  it is Released or Obsolete, and that version keeps the state and revision of the one it replaces. The renamed file itself gets no
  new version. It is all or nothing, and refused while any of the files is checked out. An old name is never given to another
  file. The drawing with the same name comes along unless unticked.
- Details Claude chose for the server (2026-12-23): backups at 02:30 keeping the newest 14, a damage check every Sunday, a
  backup before each upgrade, and warnings on the web page when one fails or is overdue. The encrypted cloud copy uses
  restic and is off until k picks a provider. Nothing about backups runs or warns until k connects them. Until then, an
  upgrade first copies the database and the old programs aside and keeps the newest 3, and the server removes temporary files
  left by cut-off uploads once they are a day old.
- The copy before an upgrade also gets a hard link to every stored file (Claude's proposal, 2026-12-25). Otherwise content that a
  check-in replaced would be missing after going back. So without backups, replaced content stays on the drive until 3 more upgrades
  have been made, though nobody can reach it through the vault.
- Optional check-in comments, and revisions 0, 1, 2 set by the system.
- Details Claude chose for signing in (2026-12-24): keys stay underneath. Signing in makes a key for that computer, and only
  the key is stored there. The server keeps an Argon2id hash of the password, set with `pdm password-set`, which needs at
  least 8 characters. Setting it again ends every sign-in, and leaves keys from `pdm key-add` alone. Signing in never
  replaces such a key. After 5 wrong attempts in a row the server makes everyone wait, from 1 second doubling to at most 30,
  and checks one password at a time. The web page's key only reads, and Sign out revokes it.
- Parts made by FastLib get no Drawn By (k, 2026-12-25). FastLib asks for that with `no_author` at the check-in.
- Drawings take their number and title from the model as you work (k, 2026-12-25). Claude's choices: when a drawing is saved,
  comes to the front or gets a view, and never into a read-only one. A writable one outside the vault folder is filled too.
- Settings refuse to keep a folder with files in it when the server address changes, unless told that the new address leads to
  the same vault (2026-12-24).
- Only the copy in the vault folder counts for a file that is in the vault; another file with the same name is refused. A new
  file can still be added from anywhere by itself (Claude's choice, 2026-12-24). Those that an assembly or drawing uses are
  copied into the vault folder first, since 2026-12-25.
- A folder is taken into use as the vault folder only if it is empty or every file in it matches the vault, or the user
  says it holds the vault's files. Names sent by the server are checked again on the PC before they become paths
  (Claude's choice, 2026-12-24).
