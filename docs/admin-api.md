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
