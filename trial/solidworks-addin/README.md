# SOLIDWORKS trial add-in

Build step 1 of the [spec](../../docs/spec.md#build-order). It answers two questions on the student version of
SOLIDWORKS 2026: does our own add-in load, and do file properties survive being written, saved, closed and reopened?

It creates its own part, assembly and drawing, so no existing CAD files are needed.

> **Passed on 2026-12-22.** All 92 checks passed in SOLIDWORKS 2026 (34.2.1) with a student licence. It used one simple
> part, one assembly containing it and one drawing. Nested assemblies and several configurations are still untested.

## Run it

You need the Windows PC with SOLIDWORKS, and an administrator account. Nothing else has to be installed.

1. Close SOLIDWORKS. If you downloaded a zip, right-click it and choose **Extract All**.
2. Right-click `Install.cmd` and choose **Run as administrator**. If Windows warns about an unknown publisher, choose
   **More info**, then **Run anyway**. Wait for the green **Installed** line.
3. Start SOLIDWORKS and open **Tools > Add-Ins**. Tick the left box beside **PDMLite trial** and press **OK**.
4. With no files open, choose **Tools > PDMLite trial > Run the round trip**. Files open and close by themselves for a
   minute or so. Leave SOLIDWORKS alone until a report opens in Notepad.
5. Copy the whole report into the project chat, whether it passed or failed.

Reports and test files are kept in `Documents\PDMLite trial`, in a new folder for each run.

## Optional: read a file of your own

Open a part, assembly or drawing and choose **Tools > PDMLite trial > Read the open file (changes nothing)**. It lists
the properties and references. Don't save a commercial file from the student version, because
[the watermark is permanent](https://www.javelin-tech.com/blog/2026/07/guide-to-educational-watermarks-in-solidworks-models/).
That report contains the file's names and properties, so don't share one from a file that isn't yours.

## If something goes wrong

| What you see | What it means |
| --- | --- |
| "The SOLIDWORKS API files were not found" | SOLIDWORKS is in an unusual folder. Follow the command in the message. |
| PDMLite trial is not in the Add-Ins list | Registration failed. Send the text from the install window. |
| The tick disappears, or a "could not start" message | SOLIDWORKS refused the add-in. Send the message. This is a real trial result. |
| A **FAIL** line in the report | Also a real result. Send the whole report. |

## Remove it

Close SOLIDWORKS, then run `Uninstall.cmd` as administrator. Your test files are left alone.

## For developers

- `setup.ps1` compiles `*.cs` with the .NET Framework compiler that is part of Windows, against the API files in the
  SOLIDWORKS install. That compiler only accepts C# 5, so avoid newer syntax.
- It installs to `C:\Program Files\PDMLite Trial` and registers under `HKLM\SOFTWARE\SolidWorks\Addins`.
- C# is a proposal for the final add-in, not a decision. The trial also shows whether it is a good fit.
- This is throwaway trial code. The daily-use add-in is build step 5.
