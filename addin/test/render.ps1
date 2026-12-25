# Draws the add-in's windows and side panel to pictures, without showing them and without SOLIDWORKS running.
# It also checks the contrast of both themes and that no text is cut off.
param(
    [string]$Out = (Join-Path ([IO.Path]::GetTempPath()) 'pdmlite-pictures'),
    # Written as one word, because a list can't be passed with powershell -File.
    [string]$Scales = '100 125 150 175 200'
)
$ErrorActionPreference = 'Stop'
$addin = Split-Path $PSScriptRoot
$interop = Join-Path (Get-ItemProperty 'HKLM:\SOFTWARE\SolidWorks\SOLIDWORKS 2026\Setup').'SolidWorks Folder' 'api\redist'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('pdmlite-render-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item $temp -ItemType Directory | Out-Null
try {
    $references = 'sldworks', 'swconst' | ForEach-Object {
        Copy-Item (Join-Path $interop "SolidWorks.Interop.$_.dll") $temp
        '/reference:' + (Join-Path $temp "SolidWorks.Interop.$_.dll")
    }
    $csc = "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    & $csc /nologo /platform:x64 "/out:$temp\fake-helper.exe" /reference:System.Web.Extensions.dll (Join-Path $PSScriptRoot 'FakeHelper.cs')
    if ($LASTEXITCODE -ne 0) { throw 'The stand-in helper did not build.' }
    $sources = 'Helper.cs', 'CadFile.cs', 'VaultActions.cs', 'Relocator.cs', 'Library.cs', 'FileTree.cs', 'FileStatus.cs', 'Icons.cs', 'Theme.cs', 'Ui.cs', 'Windows.cs', 'Panel.cs', 'Account.cs', 'ExportRules.cs', 'test\Render.cs' |
        ForEach-Object { Join-Path $addin $_ }
    & $csc /nologo /platform:x64 /target:winexe /main:PdmLite.Test.Render "/out:$temp\render.exe" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.Web.Extensions.dll $references $sources
    if ($LASTEXITCODE -ne 0) { throw 'The drawing program did not build.' }
    $log = Join-Path $temp 'result.txt'
    $run = Start-Process "$temp\render.exe" "`"$temp\fake-helper.exe`" `"$Out`" $($Scales -split '[ ,]+')" -RedirectStandardOutput $log -RedirectStandardError "$log.err" -PassThru
    $handle = $run.Handle   # without this, ExitCode stays empty
    if (-not $run.WaitForExit(420000)) { $run | Stop-Process; throw 'The pictures took too long.' }
    Get-Content $log, "$log.err"
    Write-Host "Pictures are in $Out"
    exit $run.ExitCode
}
finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }
