# SOLIDWORKS add-in

Build step 5 of the [spec](../docs/spec.md#build-order): check in, check out and release without leaving SOLIDWORKS.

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

4. Start SOLIDWORKS and choose **Tools > PDMLite > Settings**. Paste the key, pick a working folder and press **Connect**.

To remove it, close SOLIDWORKS and run `Uninstall.cmd` as administrator.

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
- There is no rename yet. Renaming a file outside the vault makes it a new file.

## For developers

- `CadFile.cs` reads and writes the open file, `VaultActions.cs` holds the actions, and `Helper.cs` runs `pdm-helper.exe`.
  `Addin.cs` and `Windows.cs` are the menu, panel and dialogs.
- `test/run.ps1` runs the first three in a hidden SOLIDWORKS against a temporary vault. Run `cargo build` first, and close
  SOLIDWORKS. It takes about a minute and installs nothing.
