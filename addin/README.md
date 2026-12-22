# SOLIDWORKS add-in and File Explorer

Build step 5 of the [spec](../docs/spec.md#build-order): check in, check out and release without leaving SOLIDWORKS. The same
installer puts the vault in File Explorer.

> **Partly tested.** The code behind the buttons passed 33 checks in SOLIDWORKS 2026 on 2026-12-23. The installer, menu,
> panel and dialogs have not been tried yet. Use new parts or copies until you trust it.

## Install

1. In PowerShell, in the PDMLite folder, run `cargo build --release`.
2. Close SOLIDWORKS. Right-click `Install.cmd` in this folder and choose **Run as administrator**. Wait for the green
   **Installed** line.
3. Make a vault and a key for this PC, if you haven't yet, and start the server. Leave its window open:

   ```powershell
   $env:PDM_VAULT = "C:\PDMLite\vault"
   .\target\release\pdm.exe init
   .\target\release\pdm.exe key-add MY-PC
   .\target\release\pdm-server.exe
   ```

4. Start SOLIDWORKS and choose **Tools > PDMLite > Settings**. Paste the key, pick a vault folder and press **Connect**.

To remove it, close SOLIDWORKS and run `Uninstall.cmd` as administrator. Files that were downloaded stay in
the vault folder; the ones that were only listed disappear from it, not from the vault.

## Use it

The PDMLite panel at the side of SOLIDWORKS shows where the open file stands. The same actions are in **Tools > PDMLite**.

| Action | What happens |
| --- | --- |
| Open from vault | Finds a file and gets the latest version of it and everything it uses |
| Check out | Reserves the open file and makes it editable |
| Check in | Saves the file, reads its properties and references, and stores a new version. A new file is added |
| Undo check-out | Lets go of the file. If you changed it, your copy stays and you are told what to do |
| Release, New revision, Minor edit, Finish minor edit, Retire, Reinstate | The [workflow](../docs/spec.md#workflow-and-revisions) |

- Check in parts before the assemblies and drawings that use them. If you forget, you get a list.
- The data card is filled from the file's properties with the same names, such as `Description` and `Material`. A
  configuration's own value wins, and Material falls back to the material applied to the part.
- At check-in the add-in writes `Revision` and `Part Number` into the file, for use in title blocks. A new part only gets
  its number when it is added, so the number is in the file from the second check-in.
- Toolbox parts count as parts the assembly uses, so they have to be in the vault too.
- New files get the same folder in the vault as they have in the vault folder on this computer.
- There is no rename yet. Renaming a file outside the vault makes it a new file.

## The vault in File Explorer

The vault appears as **PDMLite** under **This PC**, next to your drives, with every file in the vault. A file is downloaded, and
checked for damage, when something first opens it. The Status column shows its state, who has it checked out, and whether
your copy is old or has changes.

Right-click a file and choose **Show more options > PDMLite** for the actions above and **Get latest version**, which also gets
the parts an assembly uses. Shift+F10 on a selected file goes straight to that longer menu.

- Checking in a SOLIDWORKS file needs SOLIDWORKS to read its properties. It is used if it's running, and otherwise started
  in the background for the occasion. Other files, such as PDFs, go straight in.
- Vault files can't be renamed, moved or deleted here unless they are checked out, because assemblies would lose their
  parts. Move one on the server with `sudo pdmlite move NAME FOLDER`, and it moves here too.
- A downloaded file stays at its version until you check it out or get the latest, as in SOLIDWORKS PDM.
- Copies with changes that aren't in the vault are never replaced, moved or removed.
- `pdm-explorer.exe` keeps the folder up to date, starting when you sign in. While it isn't running, or the server isn't, only
  downloaded files open. Its last messages are in `%APPDATA%\PDMLite\helper.log`.
- The vault folder can't be inside OneDrive or a Temp folder, and needs an NTFS drive.

## For developers

- `CadFile.cs` reads and writes the open file, `VaultActions.cs` holds the actions, and `Helper.cs` runs `pdm-helper.exe`.
  `Addin.cs` and `Windows.cs` are the menu, panel and dialogs. `Menu.cs` is the program behind the Explorer menu.
- The folder itself is in `crates/helper/src/explorer.rs`, on the Windows Cloud Files API. Its test runs with `cargo test`, only
  on Windows.
- `test/run.ps1` runs the actions, from the add-in and from the Explorer menu, in a hidden SOLIDWORKS against a temporary vault. Run `cargo build` first, and close
  SOLIDWORKS. It takes about a minute and installs nothing.
