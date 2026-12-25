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
A file and a folder can't have the same name in one place, because Windows can't have that: whatever would make it so, also adding, renaming, moving or
recovering a file, gets 409. A vault that has such a pair from before keeps working.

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

## k's fields (from k's cleaned property files, 2026-12-24)
The originals are never opened, copied or quoted: use only k's own copies. Lists there are k's data: load them
in PDM Admin, don't put them in Git; tests use made-up lists.
F1. Label = SOLIDWORKS property: Part No = PartNo (the vault's number, written into the file; `Part Number` stays written too, for existing title blocks), CAD Number = CadNum,
    Description = Description, R&D Number = Number, Part Name = PartName, Material = Material, Heat Treatment = HeatTreatment, Surface Treatment = SurfaceTreatment,
    Drawn By = DrawnBy, Date Drawn = DateOfDrawing, Checked By = CheckedBy, Approved By = ApprovedBy, Watermark = Watermark, Project Path = ProjectPath, Weight = Weight.
    The `property` of a variable maps them. PDMLite's own names of today must keep working, so a variable may name several properties, tried in order: k's first, then today's.
    Drawings have no CAD Number, Material, Heat Treatment or Surface Treatment of their own.
F2. PDM Admin gets "Import from property file" (.prtprp, .asmprp, .drwprp; XML): shows what would be made or changed (labels, properties, types, lists, which file types) and changes
    nothing until confirmed. Server: only the variables API. Lists are suggestions, free text stays allowed.
F3. Filled in: Drawn By and Date Drawn when a file is first added, if empty. Project Path (the vault folder) and Watermark (the state's name) are worked out by the vault and only
    shown. Writing Checked By and Approved By into the file on release is NOT decided yet: keep them as variables, don't build that.
F4. Weight, source "mass", kg with 3 decimals, applies to parts and assemblies, per configuration (R3). Never typed. An assembly's is SOLIDWORKS' own total, not a sum by the vault.
    Drawings have no weight of their own: the title block and the panel show that of the model. At check-in the add-in writes it into the model as the property Weight, as it does Revision.
    A part without a material has a density SOLIDWORKS made up, so its weight is wrong: leave it out, unless the mass is overridden, and say why. An assembly with such parts keeps its weight
    but says that it may be wrong and which parts cause it.
F5. Not decided: a Thickness field; which fields are required.

## Changes (server side, k's fields)
20. F1: GET /variables items have `properties` (all of them, tried in order) beside `property` (the first). POST/PUT take `properties`;
    a PUT with only `property`, still the first one, keeps the others. A changed `property` sent with the old list means just the new one.
21. F3: Watermark and Project Path have `worked_out`: "state" or "folder". The card gives their values in a separate object,
    `worked_out: {name: value}`, not in `card`'s fields (an absent path is the top folder). Sent in a card they are ignored, and they can't be
    required. SHOW THEM from there.
22. F2: a "text" variable may have `values`, which are suggestions only. This is how the importer sets lists on built-in variables,
    whose type can't change. "list" still needs at least one value.
23. F1: built-in names stay today's ("Part Number" is the vault's own, so it is no variable; so is "Checked By", which therefore stays filled by
    the vault on release and is not a variable as F3 words it). New built-ins: R&D Number, Date Drawn, Approved By, Weight, Watermark,
    Project Path. Document Number, Project Name and Project Number stay. CAD Number, Material, Heat and Surface Treatment don't apply to
    drawings. The server stores a weight as sent: the three decimals are the add-in's. Filling Drawn By and Date Drawn is the add-in's.

## Checking and approving (k, 2026-12-24; wins over "add none by default" and the decision of 2026-12-22 for no review step)
k: "add seperate workflow states for check by and approved to the pdm with field to enter the initials and date of the checker". The details below are the coordinating session's.
W1. Default states: In Work (editable), Checked (locked, key checked), Approved (locked, key approved), Released, Minor Edit, Obsolete. Default transitions:
    In Work -> Checked "Check" (key check); Checked -> Approved "Approve" (key approve); Approved -> Released "Release" (key release, effect release);
    Checked -> In Work and Approved -> In Work "Send back" (keys check-back, approve-back; need a comment); the other five as today, so Minor Edit -> Released stays direct.
    The old In Work -> Released is retired. The old path /release works from Approved, and from In Work answers 409 saying that the file must be checked and approved first.
    Existing vaults get this in the migration if their workflow is still the default one. Files keep their state; none is moved.
W2. A transition may have "asks": [{variable, label, required, prefill: "initials"|"today"|"none"}] and "comment_required". POST .../transition takes "values": {variable: value};
    a missing required one is 400 with its label. By default: Check asks Checked By and Checked Date; Approve asks Approved By and Approved Date; Finish minor edit asks Checked By and
    Checked Date; all required. Editable in PDM Admin.
W3. New variables: Checked Date = CheckedDate, Approved Date = ApprovedDate (type date). These four can only be set by a transition, never by a card at check-in. Initials: 1 to 5 letters, kept in
    capitals. Dates are calendar days (YYYY-MM-DD), not in the future; shown in the user's own format.
W4. Users get "initials", editable by an administrator and by the user, used to fill the box in advance; both fields can be changed before confirming. The signed-in user and time are always
    logged beside them, so typed initials never replace who really did it. One person may check and approve their own work by default; an option on the transition, "not by the same person
    who checked it", is off.
W5. Values belong to the round: sending back or New revision clears all four on the card; Minor edit clears only Checked By and Checked Date, set again by Finish minor edit. The history keeps
    every earlier value. The release no longer fills in Checked By itself.
W6. Several files at once (an assembly with its parts): one dialog, one set of initials and date for all ticked files, all or nothing as with release today.
W7. Windows: the dialog shows the files, the asked fields and the comment. The panel and menus take the names from the workflow, not fixed ones. The locked states get an icon of their own.
W8. Writing the four values into the SOLIDWORKS file for the title block is still not decided (F3).

## Review of PR 31 (coordinating session)
V1. A transition with effect "none" into a released state is refused unless the file's latest version is the one its latest revision names; the workflow check refuses "none" straight from
    an editable or locked state to a released one. The workflow editor should not offer it.
V2. Worked-out values (Watermark, Project Path) are in the card's `worked_out`; variables have `properties` (a list) beside `property`.

## Who builds what on Windows (coordinating session, 2026-12-24)
A = the Windows agent (folder scratchpad/admwin). B = the administration agent (folder scratchpad/admin-ui, branch admin-ui, on top of readable-windows and admin-server).
S1. B owns the new folder `admin/`: the pages Users, Groups, Variables (with Import from property file), Workflow, History, a small Vault status page, and later Jobs. All else on Windows is A's:
    crates/helper, crates/working, addin/, setup.ps1, the tray icon, signing in and out, the add-in, the right-click menu, Explorer.
S2. One program, PdmLite.Admin.exe: A makes its start, tray icon, sign-in window and the hiding to the tray, in addin/Tray.cs. B makes the window it opens:
    `public class AdminWindow : PdmForm` with the constructor `AdminWindow(Theme theme, IAdminClient client)` in admin/. Closing or minimising it hides it to the tray; Exit is in the tray menu.
    Until A's part is there, B starts the window from a small test program of its own, and never makes a second tray icon or sign-in window.
S3. Shared code (addin/Ui.cs, Theme.cs, Icons.cs, Helper.cs) is A's. B uses it and doesn't change it, but asks A for what is missing. A keeps its public names stable, or tells B.
S4. All requests go through pdm-helper, which alone holds the key: `pdm-helper api` (see "Signing in on Windows"), one JSON object on standard input {method, path, body?}, answering {"ok": ...} or an error with its status.
    It takes only paths of /admin/, /workflow, /variables, /folders and /me (not sign-in or passwords in arguments), and never prints the key. A makes it, early and in a small commit.
    B's `IAdminClient` has `Task<object> Send(method, path, body)`; the real one runs pdm-helper, the test one answers from memory.
S5. C# 5, built with Windows' csc, like the add-in. Never on k's screen: windows are drawn off screen as in addin/test/render.ps1.
S6. The window is for administrators; for others it says so and shows nothing. The server refuses in any case.

## Changes (server side, checking and approving: names settled, built in the second pull request)
24. A transition (GET /workflow, GET /files/NAME/transitions, PUT /admin/workflow) has "asks": [{"variable": "Checked By", "label": "Checked by",
    "required": true, "prefill": "initials"|"today"|"none"}], "comment_required": bool and "not_by_checker": bool. "variable" is the
    variable's present name (a PUT may use any name it had). PUT may leave the three out: empty and false.
25. "values" in a transition request are {variable name: text}. Only variables that the transition asks may be given (400 otherwise).
26. Users have "initials" in GET/POST/PUT /admin/users (left out of a PUT, they stay) and in GET /me. A user sets their own with
    POST /me/initials {"initials": "KB"}. Empty, or 1 to 5 letters, kept in capitals.
27. Variables have "set_by_transition": true for Checked By, Checked Date, Approved By, Approved Date (left out when false). Never send
    them in a card: 400, like any field the vault sets. Their values are in the card's "fields".
28. W6: POST /transition {"transition": id, "files": ["NAME", ...], "values": {...}, "comment": "..."} moves several files in one step,
    all or none, and answers the files in the order asked. The order given does not matter: what is used goes first. A refusal names
    the file. POST /files/NAME/transition takes {"transition", "comment"?, "values"?}.

## Writing the approval into the file (k said yes on 2026-12-24; replaces F3's and W8's "not decided")
P1. On Release and Finish minor edit, the file gets CheckedBy, CheckedDate, ApprovedBy, ApprovedDate and the revision as custom properties, so that title blocks show them. Finish minor edit
    writes the new Checked values and keeps the Approved ones that the released file had. Dates are written as text in the user's own Windows date format.
P2. The content changes, so the released version is a new one, with the comment "Approval written into the file" and the version it was made from. New version, release and the references of
    parents to it are ONE step on the server, all or nothing, for a file or a whole assembly with its parts and drawings; children first. Relocate already does something close.
P3. The server can't look into the file, so it can't check that only properties changed. It accepts this only as part of such a release, from someone who may use the transition, with the
    checksum of the version it was made from, and refuses it if a newer version exists. The history shows both versions.
P4. Windows makes it from fresh copies of the approved versions in a temporary folder, never from the local file, which may differ. If anything fails, nothing is released or changed.
    From the right-click menu SOLIDWORKS is used as for check-in today. Files that aren't SOLIDWORKS files, and releases with `pdm` on the server, are released without it, and say so.
P5. If writing isn't possible (SOLIDWORKS missing, or the file saved by a newer version), offer: cancel, or release without. Never choose for the user.
P6. Exports of a transition run on the new released version, so a PDF has the initials.
P7. The property names in the title block come from k's drawing template, which is still to come. Keep the names in one place.

## Changes (server side, writing the approval into the file: the request's exact form)
29. P2/P3: POST /api/v1/transition-with-content, sent like /relocate: one line of JSON, a line break, then the new contents one after
    another in the order of "updates". The line:
    {"transition": id, "files": ["A.SLDASM", "P.SLDPRT"], "values": {...}, "comment": "...",
     "updates": [{"name": "P.SLDPRT", "version": 3, "checksum": "...", "size": 1234,
                  "written": {"Checked By": "KB", "Checked Date": "2026-12-24", "Approved By": "AB", "Approved Date": "2026-12-24", "Revision": "1"},
                  "configurations": {...}, "active_configuration": "..."}]}
    "files", "values", "comment" mean what they do in POST /transition (28); "files" lists every file moved, "updates" those of them that
    get new content (at least one, each listed in "files"). "version" is the version the content was made from and must be the latest
    (409 otherwise). "written" is optional but send it: what was put into the file, dates as YYYY-MM-DD. The server refuses (409) if it
    differs from what the card will say after this step, so a send-back and new approval in between can't leave old initials in a file.
    Only the names shown are allowed in it. "configurations" may be left out (kept).
    Only transitions whose effect is release or keep_revision take content (400). Answer: as POST /transition, the files in the order asked.
30. The server copies the card, configurations and references of the source version to the new one; a reference to a file that gets a new
    version in the same request points to the new one. A file in "files" without an update that uses such a file also gets a new version,
    with the same content, so that the released set fits together. The new version's comment is "Approval written into the file, from
    version N" ("References updated, from version N" for one with the same content). All or nothing.
31. For the values to write before sending: GET /files/NAME gives "next_revision", GET .../versions/N/card "fields" gives the four (for
    Finish minor edit the Checked ones are those about to be sent in "values").

## What k's title block reads (A3 sheet format, read 2026-12-24; settles P7, corrects F1 and F3)
T1. From the DRAWING's own properties ($PRP): PartName (the title), PartNo (twice), Revision (twice), CadNum, DrawnBy with DateOfDrawing beside it, CheckedBy, ApprovedBy, Watermark (large, red),
    ProjectPath (after "PDM Vault:"). From the MODEL ($PRPSHEET): Material, HeatTreatment, SurfaceTreatment, Weight (followed by "Kg" in the format, so write the number only).
T2. So a drawing does need PartNo, PartName, CadNum and Number in its file. At check-in the add-in copies them from the one model the drawing shows, if the drawing's own is empty or was filled this way
    before; one typed by k that differs is kept, and the check-in window says that it differs. CAD Number therefore applies to drawings too. With several models: only those that agree, else leave it.
T3. Watermark and ProjectPath must be IN the drawing file, not only shown. At check-in: ProjectPath = the vault folder, Watermark = "NOT RELEASED". The step of P2 at release clears Watermark
    and sets ProjectPath. The card keeps showing the state's name (F3). They change no file by themselves: a move or a retirement is seen in the file at its next version. Both are worked out,
    so a difference in them alone never makes a file "changed". The words are PDMLite's proposal and a setting.
T4. The model's Material property must be filled for the title block. If it is empty and a material is applied, the add-in writes the applied material's name into it at check-in; never over a value.
T5. CheckedDate and ApprovedDate have no box in the format yet. Write them anyway (P1).

### Server side of W and F, as built in `admin-fields` (changes 13, 23 and 30 are corrected here)
32. Replaces 13: "state" is always one of the four old values (in_work, released, minor_edit, obsolete); "state_key" is sent beside it when the real
    key differs (checked, approved, or a state added later), and `state_base` is gone. Read the key as `state_key`, or `state` if it is left out.
33. Corrects 23: "Checked By" is now a variable, set only by a transition. CAD Number applies to drawings too (T2).
34. In POST /transition-with-content, "written" may also have "Watermark" and "Project Path" (T3). They stay worked out on the card. (Built in the next PR.)
35. Changes of state in /log and in GET /files/NAME/versions carry "values": {variable: value}, what that change set; an empty value was cleared.
36. In "asks", "variable" may be given by any name the variable has or had; the answer also carries "variable_id", which PUT ignores. The old paths
    POST /files/NAME/release, finish-minor-edit and so on take {"comment"?, "values"?}. finish-minor-edit is refused (400) without its values, so the
    helper's `change-state finish-minor-edit` has to send them.
37. Migration: only a workflow exactly as before gets Checked and Approved. Releases made before show whoever released as "Checked By", with that day.
38. Initials (users and Checked By / Approved By) are 1 to 5 letters, stored in capitals. POST /me/initials {"initials": ""} clears a user's own.

### Writing the approval into the file, as built in `release-content`
39. As 29 and 30. "Watermark" and "Project Path" in "written" are accepted and not compared. A wrong checksum is 400. The log gets
    "write_approval" for a new content and "update_references" for a parent that got a new version with the same content.
40. A part released with new content leaves assemblies that were built from the version before it: they can still be released, because the
    vault records which version each was written from (schema 13). Their references stay on the version they were built from.

## Notes from B (PDM Admin)

- PDM Admin changes one's own password with `POST /me/password {old, new}`, so this computer stays signed in. Others' go through
  `POST /admin/users/ID/password`.
- Run against a real throwaway server, both without and with `asks` in the workflow: users, groups, variables, import,
  workflow, history, status. A server without `asks` gets no such controls.
T7. (Seen in tests, 2026-12-24) A drawing works out a linked weight ("SW-Mass") in the DRAWING's mass unit, not the part's: with a grams drawing template a 1.04 kg part reads "1036.80 kg". k's part, assembly and
    new drawing templates are all set to kilograms. The add-in must take the weight for the card from SOLIDWORKS' mass properties in kg, never from the text of the property, and at check-in of a drawing warn
    if its mass unit isn't kilograms while its format shows Weight. KS-Part has no Revision property (KS-Assembly has): the add-in adds missing properties itself.
T8. k's drawing templates KS-Drawing-A3/A2/A1 now show CheckedDate and ApprovedDate beside the initials, so T5 is out of date. Title box: about 29 capitals fit on one line.

### Actions on transitions, as built in `transition-actions`
41. A transition has "actions": [{id, name, kind, applies_to, options, name_pattern, enabled, order}]. In PUT /admin/workflow, leaving "actions" out keeps
    them; [] removes them. A new one has no "id". applies_to left out is all that the kind can do: pdf drawings; stl and step parts and assemblies; dxf_flat and
    dxf_bend parts; macro all. options: {"quality": "fine"|"coarse"} for stl; {"file": "X.swp", "version": 3, "checksum": "..."} for macro; none otherwise.
    name_pattern may use {name} {revision} {version} {part_number} {config}. At most 20 actions on a transition.
42. GET /jobs[?state=waiting|running|done|skipped|failed] -> [{id, file, version, revision, action, state, attempts, message, by, at, computer?, lease_until?}],
    oldest first. POST /jobs/ID/take answers the job (409 if not waiting). Only the same user and computer may then finish it, within 10 minutes (409 after).
43. POST /jobs/ID/done: one line {"name": "P_R0.step", "checksum": "..."}, a line break, the bytes. The answer is the export
    {id, job, file, version, revision, action_id, action_name, kind, name, checksum, size, by, at}. One upload per job.
    POST /jobs/ID/skipped and /failed take {"message": "..."}; failed goes back to waiting until the third attempt. POST /jobs/ID/again (admin) answers the job.
44. GET /files/NAME/exports lists exports, newest first; GET /exports/ID/content downloads one.
45. Replaces the fixed 10 minutes of 42: POST /jobs/ID/renew (empty body, right as for take) gives the user and computer that hold a running job another
    10 minutes from now, and answers the job. It isn't another attempt. 409 for anyone else and once the lease has ended. A program doing a long job
    should renew about every 3 minutes.

## New files dropped in from File Explorer

k, 2026-12-24: "files that are put in the vault from file explore should be automatically uploaded and checked in to the
vault". The rules below are Claude's.

X1. pdm-explorer adds a new file (one the vault doesn't know) that appears anywhere in the vault folder, in the vault
    folder it lies in, and leaves it checked in and read-only. Version comment "Added from File Explorer". Subfolders too.
X2. Only what appears after this is first switched on. What already lies there then is remembered and left alone until it
    is checked in by hand.
X3. Only a finished file: size and time the same for 10 seconds, and no program has it open for writing. Never hidden or
    system files, or ~$*, *.tmp, *.temp, *.crdownload, *.part, *.partial, *.bak, *.swp, Thumbs.db, desktop.ini.
X4. A file that SOLIDWORKS made or has open (a ~$ file beside it at any time since it appeared) is left to the add-in.
X5. SOLIDWORKS files are added too, marked as unread. Such a file can't be checked, approved or released until it has
    been checked in once from SOLIDWORKS. The panel and card show "Open it in SOLIDWORKS and check it in once".
X6. A name the vault already has, anywhere, also a former or deleted one: not uploaded, not renamed, left as it is, and k
    is told which file has the name.
X7. Signed out, server away or no Edit right: it waits and is tried again; told once. Never lose or change the local
    file: only the read-only attribute, and only after the server confirmed the same checksum. If the file changed during
    the upload, it isn't made read-only and the difference is told.
X8. More than 100 files or 1 GB at once: asked first, once, by the program by the clock.
X9. The program by the clock tells the result in one notification, problems by name. Its Settings get "Add new files in
    the vault folder to the vault by themselves", ticked at first.
X10. A file that replaces a checked-out one stays checked out. One that replaces a checked-in one is handled as before.

### As built in `auto-add`
46. X5: "unread": true (left out when false) on a file, a version and a card. POST /files/{name}/add-dropped takes one line
    {"checksum": "...", "folder": "..."}, a line break and the bytes; a route of its own so that an older server, which
    wouldn't mark the file, refuses. Needs the edit right. Only parts, assemblies and drawings are marked. The helper's
    setting is "add_new_files" (setup takes it, settings answers it).
47. X5: only a check-in that states references clears the mark, so `pdm check-in` without --uses keeps it. The references
    of an unread version are still an empty list, and programs have to look at "unread". Renaming or deleting a part can't
    see that an unread assembly uses it.
48. X2: a file that is left out (there at the start, open in SOLIDWORKS, or Cancel) is remembered by its place. It stays
    left out when renamed or moved: known by size and time written, once its own place is empty, so a copy of it is added.
    A place that has been empty for 10 seconds is forgotten. It all belongs to one vault folder and one server address,
    and starts over when either differs. Switching off forgets all of it, so switching on again leaves alone what is there then.
49. X3: empty files, .tmp* (PDMLite's own downloads) and hidden folders are left too. Nothing is added until no new file
    has appeared for 10 seconds. X4's ~$ rule is for parts, assemblies and drawings.
50. X8, X9: beside the settings file, pdm-explorer writes NAME.tell.json {"text"} and NAME.ask.json {"id", "text",
    "files"}; the program by the clock removes the first once shown and answers the second in NAME.answer.json
    {"id", "yes"}. Cancel leaves those files out for good.
51. X6, X7: a file at the place the vault has that name, or a read-only copy, is a copy of the vault's file and nothing is
    said. An upload that got no answer is looked up and, if not stored, sent again after 30 seconds; a refused one after 5
    minutes, or when the file changes.
52. Replaces the holding of a job while the user is at work: POST /jobs/ID/give-back (empty body, right as for take) puts a
    running job back to waiting for the user and computer that hold it. That take isn't counted as an attempt, and the log
    of the file gets "give_back_job". 409 for anyone else and once the lease has ended. The add-in gives a job back when it
    can't be started right after it was taken; against a server without the request it holds and renews it as before.
53. A file marked "unread" is offered no change of state by the add-in, whatever the state it would lead to.

## Replacing the latest version

k, 2026-12-24: "there should also be an option to overwrite a previous version to cut down on version bloat". The rules
below are Claude's.

O1. A check-in can put the new content in place of the latest version. It is asked for each time and is never the default.
    The version keeps its number. Its content, comment, time, user, card, references and configurations become the new ones.
O2. Only the latest version, only by the user and computer that have the file checked out, and only with the edit right.
O3. Refused, with the reason, if anything recorded rests on that version: it was released or carries a revision; it went
    through a change of state that gave values (such as initials) or led to a state that isn't editable, also if it was
    sent back since; any version of any file uses it, deleted files included; or a job, an export or a written approval
    was made from it. A plain move between editable states, such as Start work, is no obstacle.
O4. All or nothing: the new content is stored and checked first, and the version changes in one step after that.
O5. The history keeps what was replaced: checksum, size, comment, time, user and computer. The content itself is removed
    from the server once it was replaced more than a day ago and no version or export has the same content. The day lets
    a backup finish that was running. Backups made earlier keep it. After that, nobody can get it back from the vault.
O6. A local copy of replaced content is an old copy. It is shown as such, is not taken for the latest version by a check-in,
    a change of state or an assembly that uses it, and is replaced by Get latest or Check out, like any older version. It
    is never cleared by "Free up space" or signing out, because the vault may not have it any more. A copy with changes is
    kept, as before.
O7. The check-in window has "Replace the latest version". It is grey if no file allows it, and the window says why. With
    several files, those that allow it are replaced and the others get a new version. The list says which.
O8. A new part or assembly is checked in twice, the second time with its part number in it. That replaces version 1 and
    keeps its comment.

### As built in `overwrite-version`
54. GET /files/{name}/overwrite (view) -> {"version": 3, "reason": null}, or the reason why version 3 can't be replaced.
55. POST /files/{name}/overwrite (edit) takes an upload like check-in, with "version": the version to replace, which must be the
    latest. Answers the version. 409 if it is refused. add and check-in refuse a line with "version".
56. An older server has no such route, so nothing is added instead, and pdm-helper says that the server is too old. In the
    same way the helper has commands of its own, "overwrite" and "overwritable", which an older helper doesn't know.
57. A version carries "overwritten": [{checksum, size, comment, at, user, computer, replaced_at}], newest first, left out when
    empty. A file carries "latest_checksum", because its number alone no longer tells whether a copy is up to date.
58. The log has the action "overwrite". On the server, `pdm checkin FILE --replace` does the same.
59. Schema 16 has the table "overwritten". The database itself still refuses any other change to a version. The server looks
    for content to remove when it starts and every hour.
60. Programs on the PCs from before this take a copy of replaced content for one with changes, and can't download a file that
    was listed before it was replaced. Nothing is lost, but upgrade them right after the server.
61. Each update in POST /relocate and POST /transition-with-content takes an optional "made_from": the checksum of the vault content
    that the new content was made from, because a replaced version keeps its number. 409 if the latest version holds something
    else by now. Left out, only the number is compared, as before. A server from before this refuses the field (400), so upgrade
    the server before the PCs.
