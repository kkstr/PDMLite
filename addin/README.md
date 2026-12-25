# SOLIDWORKS add-in and File Explorer

Build step 5 of the [spec](../docs/spec.md#build-order): check in, check out and release without leaving SOLIDWORKS. The same
installer puts the vault in File Explorer.

> **Partly tested.** The code behind the buttons and its windows are tested in SOLIDWORKS 2026, with new files in a temporary
> vault. The installer, the SOLIDWORKS menu and the side panel are only tried by hand. Use new parts or copies until you trust it.

## Install

1. In PowerShell, in the PDMLite folder, run `cargo build --release`.
2. Close SOLIDWORKS. Right-click `Install.cmd` in this folder and choose **Run as administrator**. Wait for the green
   **Installed** line.
3. Make a vault and a password, if you haven't yet, and start the server. Leave its window open:

   ```powershell
   $env:PDM_VAULT = "C:\PDMLite\vault"
   .\target\release\pdm.exe init
   .\target\release\pdm.exe password-set NAME
   .\target\release\pdm-server.exe
   ```

4. Right-click the PDMLite icon by the clock and choose **Settings**. Enter the server address, pick a vault folder and
   press **Save**. Then sign in with your username and password. This PC gets a key and keeps that, not the password.

A PC that uses a key from `pdm key-add` keeps working. A server on another machine must be reached over Tailscale, because
the password isn't encrypted on the way otherwise.

## Signing in and out

There is one sign-in for File Explorer, the right-click menu and SOLIDWORKS. It is in the icon by the clock, which starts
with Windows. A grey dot means signed out, green signed in, and orange that the server can't be reached. The add-in never
asks for a password: when you are signed out, it offers to open the same sign-in window.

- **Keep me signed in** is off to begin with. Without it you are signed out when you sign out of Windows or restart.
- The key is stored encrypted for your Windows account, in `%APPDATA%\PDMLite\helper.json`.
- Opening a file that isn't on the PC, signed out, brings up the sign-in window. So may a virus scanner or the search
  index, so after **Cancel** it doesn't come back by itself for 10 minutes. The icon and the menus always open it.
- Signing out lists what is checked out to you first, and asks.
- Signed out, nothing is downloaded, and the right-click menu only offers **Sign in**.
- With **Clear copies from this PC when signing out** ticked, unchanged and closed copies become listed-only again.
  Checked-out files and everything they use, changed files, new files and open files are never removed or altered.
- If someone else signs in on the same Windows account, your checked-out files are read-only until you are back.

**What the password doesn't protect.** It stops the vault programs, not the disk. Anyone using your Windows account, or
with administrator rights on the PC, can still read the files that stay on it, and copy them.

**PDM Admin** is in the same icon's menu, for administrators: users, groups, variables, workflow and history. Closing or
minimising its window puts it away; **Exit** in the icon's menu ends the program. **PDM Admin** in the Start menu brings it
back: administrators get the window, others the vault folder, or the sign-in window when signed out.

**Pick an empty vault folder, or the one this PC already used with the same vault.** A folder is refused if it holds files
that the vault doesn't have at those places with that content, unless they are checked out to this PC. The message names
them: move them out. **Another server needs a new, empty folder**, because the files in the old one belong to the old vault.
Close SOLIDWORKS first, so that nothing is open from it. If you know the folder does belong to this vault, for instance
after moving the vault to another machine by restoring a backup, tick the box that says so.

To remove it, close SOLIDWORKS and run `Uninstall.cmd` as administrator. Files that were downloaded stay in
the vault folder; the ones that were only listed disappear from it, not from the vault.

## Use it

The add-in works like the one from SOLIDWORKS PDM. The same actions are in three places: the PDMLite panel at the side, the
**PDMLite** tab above the model, and **Tools > PDMLite**. Buttons that can't be used right now are grey.

The panel lists the open file and everything it uses:

- **Version** shows yours and the latest, so `2/3` means there is a newer one, `edited/3` that yours has changes, and `3 old/3` that version 3 was replaced since you got it.
- A pencil means checked out by you, a red padlock by someone else, a blue padlock that it is waiting to be approved or released, a green tick released, and a plus not in the vault yet.
- Select one or more files, then use a button or right-click. With nothing selected, the open file is used.
- Below the list are the data card, history, where used and exports of the selected file. Double-click an export to
  open it, or right-click it to save a copy.
- **Actions on a change of state** (set up by an administrator) make files such as STEP, STL, DXF or PDF. While
  SOLIDWORKS is open, the keyboard and mouse have been still for ten seconds and no open document has unsaved changes,
  the add-in does the waiting ones, one at a time, on copies from the vault. **The drawing or part is briefly visible
  while it is exported**, because SOLIDWORKS crashes when it exports one that is hidden. A job whose files you have open
  waits until you close them, and a macro waits until nothing is open. If SOLIDWORKS stops during an export, that job is
  marked as failed and is only tried again when an administrator says so. The icon by the clock says how many wait, and
  PDM Admin lists them under Jobs, with why one failed.
- | --- |
| Open from vault | Shows the vault's folders. Double-click goes into one, **Up** or Backspace goes back, and a search looks through the whole vault. Opening a file gets the latest version of it and everything it uses |
| Check out | Reserves the open file and makes it editable |
| Check in | Saves the file, reads its properties and references, and stores a new version. A new file is added |
| Undo check-out | Lets go of the file. If you changed it, your copy stays and you are told what to do |
| Change state | Offers the changes the [workflow](../docs/spec.md#workflow-and-revisions) allows, by its own names, such as Check, Approve, Release or Send back. One that asks for values, such as initials and a date, shows them beside the files, which all move together or not at all |

- **Keep checked out** in the check-in window stores a version and lets you carry on.
- **Replace the latest version** in the check-in window stores the file in place of its latest version, so that small
  corrections don't pile up. What that version held can't be fetched again. It isn't possible once the version was checked,
  approved or released, or once an assembly or drawing in the vault uses it, and the window says so. With several files, the
  list shows which are replaced and which get a new version.
- **Get latest version** also works on files that are open. SOLIDWORKS reloads them. If it has changes in them that aren't
  saved, such as edits to a file you never checked out, you are asked first, because reloading throws them away. **Check out**
  does the same when there is a newer version. To keep the edits, cancel and save a copy under another name.
- At check-in the add-in writes what title blocks read into the file: `PartNo`, `Revision`, `Weight` and `Material`
  in models; in drawings `PartNo`, `PartName`, `CadNum` and `Number` from the model shown (a value typed over one is
  kept, with a note), `ProjectPath` and the watermark `NOT RELEASED`. `DrawnBy` and `DateOfDrawing` are filled in when a
  file is first added, if empty.
- A drawing also takes `PartNo`, `PartName`, `CadNum` and `Number` from its models as you work: when it is saved, when it
  comes to the front and when a view is added. A drawing that is read-only, such as one that isn't checked out, is left as
  it is, and so is one with a model that isn't loaded. The same rules as at check-in apply.
- The weight is SOLIDWORKS' mass of the active configuration in kg. A part without a material gets none, unless its mass
  is overridden, and you are told. A weight typed into such a part stays in the file but is not used, and a Weight linked to the mass is never replaced. The other configurations keep their own properties and materials, but no weight,
  because reading it would mean switching configuration.
- Release and Finish minor edit write `CheckedBy`, `CheckedDate`, `ApprovedBy`, `ApprovedDate` and `Revision` into the
  files, and clear a drawing's watermark, so that title blocks show them. It is done in fresh copies, which the vault
  stores as new versions in the same step as the release. If that can't be done, you choose between releasing without
  and not releasing. Other kinds of files are released without.
- The data card is filled from the file's properties with the same names, such as `Description` and `Material`. A
  configuration's own value wins, and Material falls back to the material applied to the part.
- At check-in the add-in writes `Revision` and `Part Number` into the file, for use in title blocks. A new part or
  assembly only gets its number when it is added, so the add-in then checks it in a second time, in place of
  version 1. An older server gets a version 2 instead, with the comment "Part number added". If that second step fails, you are
  told that version 1 is stored and whether the file is left checked out.
- If the network goes quiet for a minute, the action gives up, so that SOLIDWORKS doesn't hang. After a check-in or
  another change it then says that it may have been stored: refresh and look before trying again.
- **Toolbox parts, and others from outside the vault folder, are copied into it** when an assembly or drawing that uses them is
  checked in, and it uses the copy from then on. The files outside are never changed, and not made read-only either.
  - The check-in window lists each one with where it goes. Unticking one that is needed, or cancelling, changes nothing.
  - Toolbox parts go in the folder of their kind: `Hardware\Bolts & Screws`, `Nuts & Washers`, `Bearings`, `Weldments` or `Gears`,
    and anything else in `Hardware\Misc Hardware`. The list is at the top of `Library.cs`. Other parts go beside the file that uses
    them. Rename or move can put them elsewhere afterwards.
  - If the vault has the same part already, in any folder, that one is used. If a size that you use is missing in it, it gets a
    new version from the library. That is refused if the vault's one is released or checked out by someone else, and if it was
    checked in again since it was copied, because the library's file doesn't have your changes. Then add the size to it yourself.
  - A different part with the same name is refused, and the message says where both are. A size that has the same name but other
    dimensions than in the vault isn't noticed.
  - Everything that uses such a part is changed at once. If something that uses it isn't checked out, check that out first.
    One inside a virtual component is refused: save that component as a file of its own.
  - The copy is an ordinary part, no longer marked as Toolbox's, because SOLIDWORKS looks for those in the Toolbox folder.
  - The assembly is closed and opened again while this is done. If it fails, everything is put back. A file that can't be put back
    is named, with the folder in Temp that holds it as it was.
  - A Toolbox part can't be checked in by itself. Check in the assembly or drawing that uses it.
- A virtual component is stored inside its assembly, and is no file in the vault. The files used by a virtual
  subassembly are, and are offered at check-in like the others.
- If a part is missing on this computer, at any level, SOLIDWORKS leaves it out of the mass. The weight then stays as it was, and you
  are told which parts to get.
- Folders are the same here and in the vault, empty ones too: one made here is added, and one made in PDM Admin appears.
  Deleting or renaming an empty folder does the same in the vault. A folder that holds files of the vault can't be renamed,
  moved or deleted: use **Rename or move** on the files. Hidden folders and temporary ones are never sent.
- New files get the same folder in the vault as they have in the vault folder on this computer.
- A file that is in the vault can only be checked in, checked out or changed from its own place in the vault folder. Another
  file with the same name, in Downloads for instance, is refused, and the message says where the vault's copy belongs. That
  also goes for a new file that you checked in by itself from outside the vault folder: work on the vault folder's copy from then on.

### Rename or move

Choose **Rename or move** in the panel's right-click menu, the PDMLite tab or File Explorer. Type a new name, pick or type a
folder, or both. The window lists the assemblies and drawings that use the file.

- Those get a new version with the new path in it. Their state and revision stay the same, also when they are released.
- It is refused, and nothing changes, while the file or anything that uses it is checked out or has unsaved work. The same goes
  for unsaved work in another part that is only open inside such an assembly, because closing the assembly would close it too. If
  that part is read-only, you are asked whether to discard the changes.
- The drawing with the same name comes along, unless you untick it.
- Files that are open are closed and opened again. If SOLIDWORKS isn't running, it is started in the background when needed.
- The old name stays reserved, so old versions keep working. The file itself can have it back.
- Assemblies that aren't in the vault are only updated if they are open.
- F2 and dragging in File Explorer don't work on vault files. On a file that is checked out they only make a new file.

## The vault in File Explorer

The vault appears as **PDMLite** under **This PC**, next to your drives, with every file in the vault. A file is downloaded, and
checked for damage, when something first opens it. The Status column shows its state, who has it checked out, and whether
your copy is old or has changes.

Right-click a file and choose **Show more options > PDMLite** for the actions above and **Get latest version**, which also gets
the parts an assembly uses. Shift+F10 on a selected file goes straight to that longer menu.

- Choosing another vault folder gives it a new entry under This PC, and takes open Explorer windows there. What was the
  old folder keeps your files and folders, with a note saying that nothing there is in the vault. If a window still shows
  the old folder, close it and open PDMLite again.
- Checking in a SOLIDWORKS file needs SOLIDWORKS to read its properties. It is used if it's running, and otherwise started
  in the background for the occasion. Other files, such as PDFs, go straight in.
- Vault files can't be renamed, moved or deleted here unless they are checked out, because assemblies would lose their
  parts. Use **PDMLite > Rename or move** instead.
- A downloaded file stays at its version until you check it out or get the latest, as in SOLIDWORKS PDM.
- Copies with changes that aren't in the vault are never replaced, moved or removed.
- A new file you put in the folder, or in a folder inside it, is added to the vault and becomes read-only, about ten
  seconds after it is finished. The icon by the clock says what was added. It is left out if the vault already has the
  name, if SOLIDWORKS has it open, or if it was in the folder before this was switched on. More than 100 files or 1 GB is
  asked about first. Untick **Add new files in the vault folder to the vault by themselves** in Settings to stop it.
- A SOLIDWORKS file added that way can't be checked, approved or released until you open it in SOLIDWORKS and check it
  in once, because its properties and parts haven't been read.
- `pdm-explorer.exe` keeps the folder up to date, starting when you sign in. While it isn't running, or the server isn't, only
  downloaded files open, and PDMLite says so. A download that was cut off, `.tmpPDMLite-...`, is removed after a day. Its last messages are in `%APPDATA%\PDMLite\helper.log`.
- The vault folder can't be inside OneDrive or a Temp folder, and needs an NTFS drive.

## For developers

- `CadFile.cs` reads and writes the open file, `VaultActions.cs` holds the actions, and `Helper.cs` runs `pdm-helper.exe`.
  `Addin.cs` is the menu and toolbar tab, `Panel.cs` the panel, `Windows.cs` the dialogs, and `Icons.cs` draws the
  icons. `Relocator.cs` renames and moves, and `Library.cs` takes in parts from outside the vault folder. `FileTree.cs` and `FileStatus.cs` work out what is listed. `Menu.cs` is the program behind the Explorer menu.
- `Tray.cs` is the icon by the clock and `Account.cs` its sign-in windows. With the files in `../admin` they make
  `PdmLite.Admin.exe`.
- `Ui.cs` sizes every window for the monitor it is on, follows Windows' text size, and catches mistakes made in our own
  windows, which are written to `%LOCALAPPDATA%\PDMLite\window-errors.log`. Window sizes are remembered under
  `HKCU\Software\PDMLite\Windows`.
- `test/render.ps1` draws the windows and the side panel to pictures, dark and light, at 100% to 200%, without showing
  anything and with a made-up vault. It fails on poor contrast, cut-off text or an error in a window. Look at the pictures
  after changing a window.
- Another program can check in a file it made with `PdmLite.Menu.exe --quiet check-in FILE`, and `{"comment": "..."}` on standard
  input. With `"no_author": true` beside it, a new file's `DrawnBy` isn't filled in. It does what the Explorer menu does without a window, and answers with one line of JSON. SOLIDWORKS must be running
  for its own files. `test/quiet.ps1` tests it with other files, without SOLIDWORKS.
- What was refused or went wrong in SOLIDWORKS or the Explorer menu is also written to `window-errors.log`.
- The folder itself is in `crates/helper/src/explorer.rs`, on the Windows Cloud Files API. Its test runs with `cargo test`, only
  on Windows.
- `test/run.ps1` runs the actions, from the add-in and from the Explorer menu, in a hidden SOLIDWORKS against a temporary vault. Run `cargo build` first, and close
  SOLIDWORKS. It installs nothing.
  - `-Suite basic` is the everyday round. `-Suite edges` is `test/Edges.cs`: the unusual cases, with the real windows opened
    off the screen and answered by a program. It walks a part, an assembly and a drawing through every step of the workflow,
    and tries odd names, property types, configurations, two computers, an unreachable server and more.
    `test/Nested.cs` adds assemblies in assemblies, virtual and mirrored parts: `-Suite nested` runs those alone.
    `test/Outside.cs` has Toolbox parts and other files outside the vault folder, with a made-up Toolbox: `-Suite outside`.
  - Without `-Suite`, everything runs, in eight parts of up to 7 minutes with a new SOLIDWORKS for each. SOLIDWORKS keeps about 50 MB
    for every file it has closed, also without PDMLite (measured on 2026-12-25), and in one go it ran short of memory. So
    `-Suite nested` runs in two parts and `-Suite outside` in four.
  - What the test says is shown as it goes. SOLIDWORKS is stopped, and the test fails with the name of the case, when it takes
    more than 12 GB (`-MostGB`) or less than 8 GB can still be committed (`-LeastFreeGB`). `memory.log` beside the results has
    what it took.
  - Any other word runs the cases whose name has it, such as `-Suite "get latest"`. Commas separate several.
  - A window that SOLIDWORKS or PDMLite leaves open is reported and closed, so a run doesn't hang.
  - After finding a bug, add a case for it first and see it fail.
