# Vault core, command line, server and helper

Build steps 2 and 3 of the [spec](../docs/spec.md#build-order), plus the first version of the server. `pdm` works on the vault
folder directly, and can be used on the server's machine while the server is running.

- `vault` is the library. The rules are in `vault.rs`, all SQL is in `db.rs`, and file contents are handled in `store.rs`.
- `pdm` is the command line.
- `working` has the rules for local copies, shared by `pdm` and the helper.
- `pdm-helper` does the vault work for the [SOLIDWORKS add-in](../addin/README.md), through the server.
- `pdm-explorer`, in the same crate as the helper, keeps the [vault folder in File Explorer](../addin/README.md#the-vault-in-file-explorer).
- `pdm-server` is the server. It turns web requests into calls on the library and has no rules of its own.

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

- On the command line, references are typed by hand with `--uses`. The SOLIDWORKS add-in reads them from the file.
- The version recorded for a reference is the one lying beside the assembly, not simply the latest. If that copy has
  changes that aren't in the vault, the check-in is refused.
- `pdm checkin FILE --replace` replaces the latest version instead of adding one, unless something rests on it, such as a
  release or an assembly that uses it.
- If the last version had references, a check-in must state them again, or say `--uses-nothing`.
- Deleting only hides a file: `pdm recover` brings it back. Until then its name stays taken. A file can't be deleted
  while the latest version of something else uses it.
- Files are read-only unless checked out, and local changes that aren't in the vault are never overwritten.

## Workflow and data cards

```powershell
pdm checkin Bracket.SLDPRT --set "Material=S355" --set "Description=Mounting bracket"
pdm card Bracket.SLDPRT
pdm check Bracket.SLDPRT --initials ab
pdm approve Bracket.SLDPRT --initials cd
pdm release Bracket.SLDPRT            # revision 0
pdm step Bracket.SLDPRT "Start Work"   # any other step, by its name
pdm minor-edit Bracket.SLDPRT         # check out, fix, check in, then:
pdm finish-minor-edit Bracket.SLDPRT --initials ab   # still revision 0
pdm new-revision Bracket.SLDPRT       # back to In Work; the next release is revision 1
pdm move Bracket.SLDPRT Projects/Bracket     # only files that nothing uses
pdm rename Bracket.SLDPRT "Bracket left.SLDPRT"
```

- The workflow above is the one a vault starts with. An administrator can change it through the server.
- A released, locked or obsolete file can't be checked out, and a checked-out file can't change state.
- An assembly or drawing is only released if everything it uses is Released, in versions that were released.
- Card values belong to a version. Fields that a check-in doesn't mention keep their value.
- The vault sets the part number, revision, state and release date. Checked By, Checked Date, Approved By and Approved Date
  are set only by `check`, `approve` and `finish-minor-edit`. `pdm send-back NAME -m "why"` returns a file to In Work.

## Vault folder

| Path | Holds |
| --- | --- |
| `vault.db` | SQLite database: files, versions, references, check-outs and the change log |
| `objects/ab/ab12…` | File contents, named by SHA-256. What a check-in replaced is removed after a day, if nothing else has the same content |
| `incoming/` | Uploads in progress. Anything left here after a crash is unused, and the server removes it once it is a day old |

Don't copy this folder by hand while it is in use. Use `pdm backup`, which can run at any time.

## Backup and restore

```powershell
pdm backup D:\backups\2026-12-22
pdm --vault C:\PDMLite\restored restore D:\backups\2026-12-22
```

Both need a new folder, and it only appears once the copy is complete and every file in it has been checked. Each
backup is a full copy, so old ones have to be removed by hand.

`pdm verify` re-reads every stored file. If it reports one as damaged or missing, copy the file with the same name from
the `objects` folder of an earlier backup. Until that is done, backups hold everything else, say what is missing, count as failed, and
remove no older backup. A restore from such a backup works the same way.

## Server

```powershell
pdm password-set NAME           # a user's password, asked twice; add --new-administrator to make one
pdm admin-restore NAME          # enable a user and make them an administrator, if nobody can get in
pdm user-list                   # users and their groups; admin-log shows what administrators changed
pdm key-add LAPTOP              # or a key by hand, printed once; add --read-only for one that can't change anything
cargo run -p pdm-server         # serves PDM_VAULT on http://127.0.0.1:7300
```

It only listens on its own machine unless started with `--listen`. The connection isn't encrypted, so use `--listen`
only with an address on an encrypted network such as Tailscale. Signing in sends the password as it is. To run it as a
service with timed backups, see [deploy](../deploy/README.md).

### Web page

Open the server's address in a browser and sign in. You can browse folders, search, download, and see data cards,
history and where a version is used. The page can't change anything: its key
only reads, and **Sign out** revokes it.

### API

Send the key as `Authorization: Bearer KEY`. It decides which computer a check-out belongs to. Paths start with
`/api/v1`, except `/health` and `/health/jobs`, which need no key, and neither does `POST /api/v1/sign-in`, which is how a key is got. Refusals come back as `{"error": "..."}`. `/health/jobs` answers `ok`, or 503 when a timed backup or damage check failed or is overdue, without saying which. `/health` answers `ok`, or 503 when the vault can't store anything, such as on a full disk, which it looks at
no more than once a minute.

| Request | Does |
| --- | --- |
| `POST /sign-in` with `{"username": "...", "password": "...", "computer": "NAME", "read_only": false}` | Answers with `key`, `user` and `computer`. Refused for a while after wrong attempts |
| `POST /sign-out` | Revokes the request's own key, if signing in made it |
| `GET /me`, `POST /me/password`, `POST /me/initials` | Who the key belongs to and what it may do; change your own password and initials |
| `GET /folders`, `POST /folders`, `POST /folders/delete` | Folders, also empty ones |
| `GET /variables`, `GET /workflow` | The card's variables, and the states and transitions |
| `GET /files/NAME/transitions`, `POST /files/NAME/transition` | What can be done with a file now, and doing it, with the values it asks for |
| `POST /transition` | The same for several files in one step, all or none |
| `GET /jobs`, `POST /jobs/ID/take`, `renew`, `give-back`, `done`, `skipped`, `failed`, `again` | The work that actions on transitions leave |
| `GET /files/NAME/exports`, `GET /exports/ID/content` | What that work made |
| `POST /transition-with-content` | A release that brings new content for some of the files, framed like `/relocate` |
| `/admin/users`, `/admin/groups`, `/admin/variables`, `/admin/workflow`, `/admin/log` | Administration. The [shared contract](../docs/admin-api.md) has the requests |
| `GET /files`, `GET /files?deleted=true`, `GET /files?search=TEXT` | Lists files. A search needs every word to appear in the name, folder, part number or latest card |
| `GET /files/NAME` | Latest version number and who has it checked out |
| `GET /files/NAME/versions` | History, newest first |
| `GET /files/NAME/versions/N/content` | Downloads a version. A download that ends early must be thrown away |
| `GET /files/NAME/versions/N/references`, `.../where-used` | What it was built from, and what was built from it |
| `POST /files/NAME/add`, `.../check-in` | Uploads a version, as described below |
| `POST /files/NAME/overwrite` | The same as a check-in, but replaces the latest version, which `"version"` has to name |
| `GET /files/NAME/overwrite` | The latest version, and the reason why it can't be replaced, or null |
| `POST /files/NAME/add-dropped` | Adds a file put into the vault folder: `{"checksum": "...", "folder": "Projects"}`, a line break and the bytes. A SOLIDWORKS file is marked `"unread"` |
| `POST /files/NAME/check-out`, `.../undo-check-out?force=true` | Takes or lets go of a file |
| `POST /files/NAME/delete`, `.../recover` | Hides a file or brings it back |
| `GET /files/NAME/versions/N/card`, `GET /files/NAME/revisions` | Data card of a version, and every release |
| `POST /files/NAME/release`, `.../new-revision`, `.../minor-edit`, `.../finish-minor-edit`, `.../retire`, `.../reinstate` | Changes the state |
| `POST /files/NAME/move` with `{"folder": "Projects/Bracket"}` | Moves a file that nothing uses to another folder |
| `GET /files/NAME/used-by` | The files whose latest version uses this one, deleted ones included |
| `POST /relocate` | Renames and moves files, and stores new versions of all that use them. See below |
| `GET /log?after=N` | Changes after entry N, oldest first |

An upload is one line of JSON, a line break, and then the file's bytes. `checksum` is the SHA-256 of the file and is
required. `card` holds data card fields to change, such as `{"Material": "S355"}`. `configurations` can give such fields for each
configuration, and a reference can name the `configuration` it uses. `references` can be left out if the last version had none, and `version` in a reference if the latest is meant.

```json
{"checksum": "ab12...", "comment": "Thicker flange", "references": [{"name": "Bracket.SLDPRT", "version": 2, "quantity": 4}]}
```

An upload in which nothing moves for a minute is given up, and so is a download after ten. A slow one isn't.

If the reply to an upload is lost, sending it again is safe: it is refused, because the file is no longer checked out.

`POST /relocate` works the same way. The line says what to rename or move, and which files use those and get new content.
The new contents follow straight after each other, in the same order. All of it happens, or none. `version` is the version that the new content was
made from, and must still be the latest. `made_from`, which can be left out, is the checksum of what that version held then. If the version was
replaced since, the request is refused (409).

```json
{"moves": [{"name": "Bracket.SLDPRT", "new_name": "Bracket left.SLDPRT", "folder": "Projects"}],
 "updates": [{"name": "Frame.SLDASM", "version": 3, "made_from": "ef56...", "checksum": "cd34...", "size": 47591}]}
```

It is shown on two lines here, but must be sent as one. `GET` requests also find a file by a name it had before.
