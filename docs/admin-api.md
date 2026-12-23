# Users, groups, variables, workflow and folders: the shared contract (version 1)

k asked on 2026-12-24 for an administration application (workflow order, custom variables, users, user groups) that minimises
to the system tray, a password in front of the vault outside SOLIDWORKS, one global login instead of signing in through
SOLIDWORKS, and folders that can be made in File Explorer. "The same way that SOLIDWORKS PDM does." Everything about how is Claude's
proposal: record it so in docs/decisions.md.

## Rules for both sides
- All paths start with /api/v1. Errors are {"error": "plain sentence"} with 400 (bad request), 401 (not signed in), 403 (no right),
  404, 409 (conflicts with what is there). Everything that exists today keeps its path, fields and meaning. Fields are only added.
- An add-in from commit 9db09de must keep working against the new server, and the new Windows programs must say plainly
  "the server is older" against the old one, not crash.
- The server enforces every right. Hiding a button is only a courtesy.
- Names of users, groups, variables and states: 1 to 64 characters, no control characters, unique without regard to case.
- Every admin change goes in an append-only admin log with who, when, what. Never passwords or hashes.
- Lists are arrays in the order to show. IDs are integers and never reused. PUT replaces the whole object, with the `changed` number
  it was read with; if someone changed it since: 409.

## Me and rights
GET /me adds: "admin": bool, "full_name": "...", "rights": ["view","edit","rename","delete","folders", "admin"], "api": 2
- view: see and download. edit: add, check in/out, undo own check-out. rename: rename, move. delete: delete, recover.
  folders: make and remove folders. admin: everything here and undoing others' check-outs. Workflow transitions have their own groups.
- A read-only key keeps only view, whatever the user may do.
- Rights are the union of a user's groups. The server makes two groups that can't be deleted: "Administrators" (all rights) and
  "Users" (view, edit, rename, folders). The present owner becomes the first administrator, with the same username and password.
  There is always at least one enabled administrator who can sign in.

## Users (admin), except the last
GET /admin/users -> [{id, username, full_name, enabled, groups:[id], last_sign_in, changed}]
POST /admin/users {username, full_name, password, groups:[id]}
PUT /admin/users/ID {username, full_name, enabled, groups, changed}     disabling ends their sign-ins at once
POST /admin/users/ID/password {password}                                ends their sign-ins
GET /admin/users/ID/computers -> [{computer, signed_in_at, last_used}];  POST /admin/users/ID/sign-out {computer}
POST /me/password {old, new}                                            any user, own password
Users are never deleted, only disabled, because the history names them. A renamed user keeps their old name in the history.

## Groups (admin)
GET /admin/groups -> [{id, name, rights:[...], built_in, members:[user id], changed}]; POST; PUT /ID; DELETE /ID (not built in, 409 with members)

## Variables
GET /variables -> [{id, name, type, unit, values, applies_to, required_for_release, property, built_in, retired, changed}]   (needs view)
POST /admin/variables; PUT /admin/variables/ID; POST /admin/variables/order {ids:[...]}
- type: "text" | "number" | "date" | "yes_no" | "list" (values: allowed texts). unit: text shown after a number, such as "kg".
- applies_to: any of "part","assembly","drawing","other". property: the SOLIDWORKS custom property it comes from; the name if left out.
- source, one of "property", "mass", "material": mass and material are read from the model by the add-in. Mass is kg as a decimal number.
- The ten fields of today become built-in variables, with today's names. Built-in ones can be retired, not deleted or retyped.
  Values already stored are never changed or lost, and old versions still show retired variables.
- Release is refused with the names of required variables that are empty. By default nothing is required.
- A card may be sent with any known variable. An unknown one is refused as today. The add-in reads /variables and sends only those.

## Workflow
GET /workflow -> {changed, states:[{id, key, name, kind, order, retired}], transitions:[{id, name, from, to, effect, groups:[id], order, retired}]}
PUT /admin/workflow with the same shape, checked as a whole. A state with files in it can't be retired: 409 with the count.
- kind: "editable" (can be checked out) | "released" (locked) | "obsolete" (locked).
- effect: "none" | "release" (next revision, checked-by and date) | "keep_revision" (release again on the same revision).
- groups: who may use it; empty means everyone with "edit".
- The start is exactly the four states and six transitions of today, with key values in_work, released, minor_edit, obsolete and transition
  keys release, new-revision, minor-edit, finish-minor-edit, retire, reinstate. k turned down extra stages, so add none by default.
- Rules the server checks: one start state, editable; every state can be reached; "release" and "keep_revision" only go from an editable to a
  released state; an editable state is only entered by "none"; at least one "release" exists.
- POST /files/NAME/transition {transition: ID}; GET /files/NAME/transitions -> those this user may use now. The six old paths
  stay and mean the transition with that key; 409 if it was retired.
- "state" in file answers stays the key; "state_name" and "state_kind" are added.

## Folders
GET /folders -> ["Parts", "Parts/Brackets", ...] including empty ones; POST /folders {path} makes it and its parents, and is fine if it is there;
POST /folders/delete {path}: only when empty, 409 otherwise. Names follow the vault's name check for folders. Without regard to case.

## Signing in on Windows
- POST /sign-in as today, for any enabled user. The key belongs to the user and the computer.
- One sign-in per Windows user serves File Explorer, the right-click menu and SOLIDWORKS. pdm-helper stays the only program that talks to the
  server or touches the key. New helper commands, all JSON on standard input and output like the present ones:
  sign-in {username, password, computer?, keep}, sign-out, session -> {signed_in, user, full_name, admin, rights, server, folder},
  api {method, path, body} for /admin, /variables, /workflow, /me and /folders only.
- A check-out belongs to the user and computer. Another user signed in on the same computer can't check in or undo it.

## Actions on transitions (version 2 of the contract, k asked on 2026-12-24; build AFTER everything above, as a PR of its own)
k wants macros on workflow states: save as STL, DXF and bend DXF for sheet metal parts, PDF, and so on.
- An action belongs to a transition: {id, name, kind, applies_to, options, name_pattern, enabled, order}. GET /workflow shows them as "actions" on each
  transition, and PUT /admin/workflow takes them. By default there are none.
- kind: "pdf" (drawings, all sheets) | "stl" (parts, assemblies; binary, mm, "fine" or "coarse") | "step" (parts, assemblies) | "dxf_flat" (sheet metal
  parts: flat outline and cut-outs, no bend lines) | "dxf_bend" (the same with bend lines on a layer of their own) | "macro".
- "macro": a SOLIDWORKS macro that is itself a file in the vault, in a released state. The action names the file and the exact version, by checksum. It is
  only set by an administrator and is refused if the checksum differs. No path, no command line, no script text typed in the window.
- A transition is never held up or undone by an action. In the same database step the server writes one job for each action that fits the file:
  {id, file, version, revision, action (a copy of it as it was), state: waiting|running|done|skipped|failed, attempts, message, by, at}.
- GET /jobs?state=waiting (edit), POST /jobs/ID/take -> a lease of 10 minutes for this computer, POST /jobs/ID/done (upload, same shape as a check-in: one JSON
  line with name and checksum, then the bytes), POST /jobs/ID/skipped {message} (such as "not sheet metal"), POST /jobs/ID/failed {message},
  POST /jobs/ID/again (admin). A lease that ran out goes back to waiting. After 3 failed attempts it stays failed.
- What comes out is an "export": kept in the vault store by checksum, tied to file, version, revision and action. Never changed or replaced: doing it again adds
  a newer one. It is not a vault file, so the rule on unique names, the workflow and check-out don't apply. GET /files/NAME/exports, GET /exports/ID/content.
  Backups, verify and restore include exports.
- name_pattern: default "{name}_R{revision}", with {name} {revision} {version} {part_number} {config}. The result goes through the vault's name check.
- On Windows: jobs run in SOLIDWORKS on a computer that has it, from the add-in while it is open, on a read-only copy of that exact version and its references
  in a folder of its own, never on the open document or the vault folder. Nothing takes the focus or changes what k has open. One at a time, only when SOLIDWORKS is
  idle, with a time limit. If SOLIDWORKS isn't running the job waits, and the tray icon says how many wait. SOLIDWORKS isn't started by itself.
- Exports are shown in the side panel and the web page, with Open and Save a copy, and in File Explorer in a read-only folder "Exports" with the vault's folders in it,
  holding the latest revision's only.
- The administration window: actions are edited on the transition, and a page Jobs shows waiting and failed ones with the reason and Try again.

## Changes

From the server side (branch admin-server, PR 31). Each settles something left open, or is the smallest change that keeps it safe.

1. Workflow `from` and `to` are state IDs (integers) in GET. In a PUT, a new state or transition has no `id`, 0 or a negative one;
   `from`/`to` may name a new state by its negative ID, and may also name any state by its key (string). `key` is optional for new
   ones (made from the name). Keys of existing ones can't change. `groups` may be left out ([]). A state or transition left out of
   a PUT is retired, not removed. The array order is the order (`order` comes back 1..n).
2. The one start state is the first state in the list that isn't retired. It must be editable.
3. Bodies: POST /admin/groups {name, rights, members?}; PUT /admin/groups/ID {name, rights, members?, changed}. PUT users/variables
   may send back the whole object as read; extra fields are ignored. POST and PUT answer with the object (PUT /admin/workflow with
   the workflow, variables/order with the list). DELETE, password and sign-out answer {}. POST /me/password answers {}.
4. Built-in groups can't be renamed, and the rights of "Administrators" are fixed (their members aren't). DELETE of a group is also
   409 while a workflow transition names it, or the transition would open to everyone.
5. A key made with `pdm key-add` belongs to no user. It keeps what it could do before (view and, unless read-only, edit, rename,
   delete, folders and forced undo check-out) and never gets /admin. Its /me says admin false, full_name "".
6. Forced undo check-out: your own check-out held on another computer needs only "edit"; someone else's needs "admin".
7. POST /me/password: a wrong `old` is 403 and counts in the guessing limit (then 429). It ends the user's other sign-ins and keeps
   the asking one. 409 for a key that belongs to no user.
8. GET /workflow, /variables, /folders and /files/NAME/transitions need "view". The transition routes need "view" plus membership of
   one of the transition's groups, or "edit" if it has none.
9. Card values are not checked against the variable's type, so that an odd property can't block a check-in. Retired variables are
   still accepted in a card (an old add-in sends all ten).
10. GET /variables items include `source`. POST /admin/variables {name, type, unit?, values?, applies_to?, required_for_release?,
    property?, source?}; PUT adds `retired` and `changed`. A renamed variable's earlier names keep meaning it, and are never given
    to another variable.
11. A user can't be renamed to, or made as, the name of an existing user (409). Computers list: `last_used` is null until first use.

## Changes from the documents review (decided by the coordinating session, 2026-12-24)
These win over anything above. Server = branch admin-server, Windows = admin-windows. R1, R3 and R5 go in now because they can't be added to history later.

R1. Comments on state changes. POST /files/NAME/transition {transition, comment?}, up to 1000 characters, also as an optional body on the six old paths. Kept in the log and
    returned by /log and the file's history, with the names of the transition and both states as they were then. Windows: an optional comment box, never a must.
R2. Signing out (Windows). Clearing unchanged, closed copies back to online-only is a setting, "Clear copies from this PC when signing out", ON by default. Checked-out,
    changed, new and open files stay as they are. If files are checked out, list them and ask before signing out. When another user signs in, files the earlier one has
    checked out become read-only until that user is back; their content is never touched. The program says that the password doesn't protect files already on the disk.
R3. Configurations. `card` stays as it is. add, check-in and relocate take an optional "configurations": {"NAME": {"VARIABLE": "value"}} and "active_configuration": "NAME";
    a reference takes an optional "configuration", and the same child may come more than once with different ones, each with its quantity. Kept per version, never changed.
    GET .../versions/N/card and .../references give them back. Mass and material are read for each configuration. A mass that can't be worked out is left out, never sent empty.
    Reading other configurations must not switch the one k has open or mark the file as changed: if one can't be read without that, leave it out and say so in the answer.
    Material keeps today's order: the property first, then the applied material. The panel shows the active configuration only for now.
R4. Workflow safety. "release" and "keep_revision" need every reference to be in a state of kind "released" at exactly the version used, as today. "keep_revision" is refused for a
    file never released. An editable state leads to at most one kind of these two. The kind of a state that holds files can't change (409). GET /files/NAME gives "next_revision",
    the one the file gets when it is next released, for the add-in to write at check-in in place of its test for In Work.
    New kind "locked": can't be checked out and isn't released, for an approval step that k may add. "release" and "keep_revision" may also start from it, and "none" may lead to it
    and from it. It isn't used by default. No database CHECK on the list of kinds.
R5. A former username is never given to someone else, as for files and variables. New history rows also keep the user's ID.
R6. Folders. Renaming an empty folder in Explorer is a delete and a make. Renaming or moving a folder that holds vault files is put back, with a plain message. Hidden,
    temporary and ~$ files and folders are never sent to the vault.
R7. GET /admin/log?before=ID&limit=N (admin), newest first. Windows: a page "History".
R8. Windows, small: "Drawn By" is filled with the user's full name on a new file if it is empty; the check-in window offers the last ten comments used on this PC.
    R2 also: copies used by a checked-out file, at any depth, are kept as well, so that a checked-out assembly still opens with all its parts while signed out.

## Changes (server side, continued)

12. GET /workflow: transitions also carry `key`. PUT /admin/workflow refuses unknown fields (400, naming the field), so send only
    changed, states{id,key,name,kind,order,retired}, transitions{id,key,name,from,to,effect,groups,order,retired}. No "actions" until
    the transition-actions PR. State names must be unique, transition names need not be.
13. File answers and the card carry `state` (key), `state_name`, `state_kind` and, for a state added later only, `state_base`: the one
    of the four first keys that behaves most like it. File answers also carry `next_revision`. In the Rust type vault::FileInfo the old
    `state` enum is that base, and `state_key`, `state_name`, `state_kind`, `next_revision` are new fields.
14. R1: /log entries for changes of state have `transition`, `from`, `to`, `comment`. The "file's history" is GET /files/NAME/versions:
    each version may carry `state_changes`, a list of such entries made while it was the latest.
15. Which revision is next, and whether an editable state can lead to both kinds of release, are judged through any chain of "none"
    moves between editable and locked states, not only the next move.
16. R7: GET /admin/log answers [{id, at, user, computer, what}], newest first; `before` is an id, `limit` is 100 if left out, at most 1000.
17. R3: a check-in or relocate update that says nothing about configurations keeps the previous version's. Given "configurations" replaces
    the whole set; "active_configuration" alone only moves which is active. Empty values are left out. Variable names in them must be
    known ones. The card gives `configurations` and `active_configuration` only when recorded; references give `configuration` only when
    recorded. where-used and "what is needed to open this" count a repeated child once, with the quantities added up.
18. GET /workflow also lists retired states and transitions (`retired: true`). GET /files/NAME/transitions lists only what the asker can use now.
19. On the server itself: `pdm admin-restore NAME` (enables and makes administrator), `pdm password-set NAME`, `pdm user-list`, `pdm admin-log`.
