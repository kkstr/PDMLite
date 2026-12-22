# Builds the trial add-in with the C# compiler built into Windows and registers it with SOLIDWORKS.
# Install.cmd and Uninstall.cmd run this. It needs administrator rights.
param(
    [switch]$Uninstall,
    # Only needed if SOLIDWORKS is not found: the folder that contains SLDWORKS.exe.
    [string]$SolidWorksFolder
)
$ErrorActionPreference = 'Stop'

$guid = '{8B0C7A52-5E0B-4C0E-9B7A-6D3B1F6E2A41}'   # the same as AddinGuid in TrialAddin.cs
$target = Join-Path $env:ProgramFiles 'PDMLite Trial'
$dll = Join-Path $target 'PdmLite.Trial.dll'
$addinKey = "HKLM:\SOFTWARE\SolidWorks\Addins\$guid"
$net = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319'
$regasm = Join-Path $net 'RegAsm.exe'

function Find-Interop([string]$folder) {
    foreach ($sub in 'api\redist', '') {
        $candidate = Join-Path $folder $sub
        if (Test-Path (Join-Path $candidate 'SolidWorks.Interop.sldworks.dll')) { return $candidate }
    }
}

function Remove-Trial {
    if (Test-Path $dll) { & $regasm $dll /unregister /nologo /silent }
    if (Test-Path $addinKey) { Remove-Item $addinKey -Recurse }
    if (Test-Path $target) { Remove-Item $target -Recurse }
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$admin = [Security.Principal.WindowsBuiltInRole]::Administrator
if (-not ([Security.Principal.WindowsPrincipal]$identity).IsInRole($admin)) {
    throw 'Administrator rights are needed. Right-click the .cmd file and choose "Run as administrator".'
}
if (Get-Process SLDWORKS -ErrorAction SilentlyContinue) { throw 'Close SOLIDWORKS first, then run this again.' }

if ($Uninstall) {
    Remove-Trial
    Write-Host 'The trial add-in is removed. Test files in Documents\PDMLite trial were left alone.' -ForegroundColor Green
    return
}

# Look where SOLIDWORKS records its install folder, newest version first, then in the usual place.
$folders = @()
if ($SolidWorksFolder) { $folders += $SolidWorksFolder }
$folders += Get-ChildItem 'HKLM:\SOFTWARE\SolidWorks' -ErrorAction SilentlyContinue |
    Where-Object { $_.PSChildName -match '^SOLIDWORKS \d{4}$' } |
    Sort-Object PSChildName -Descending |
    ForEach-Object { (Get-ItemProperty (Join-Path $_.PSPath 'Setup') -ErrorAction SilentlyContinue).'SolidWorks Folder' }
$folders += Join-Path $env:ProgramFiles 'SOLIDWORKS Corp\SOLIDWORKS'

$interop = $null
foreach ($folder in $folders) {
    if ($folder) { $interop = Find-Interop $folder }
    if ($interop) { break }
}
if (-not $interop) {
    throw 'The SOLIDWORKS API files were not found. In an administrator PowerShell window opened in this folder, run: ' +
        'powershell -ExecutionPolicy Bypass -File setup.ps1 -SolidWorksFolder "folder that contains SLDWORKS.exe"'
}
Write-Host "Using SOLIDWORKS files from $interop"

Remove-Trial
New-Item $target -ItemType Directory | Out-Null
$references = 'sldworks', 'swconst', 'swpublished' | ForEach-Object {
    Copy-Item (Join-Path $interop "SolidWorks.Interop.$_.dll") $target
    '/reference:' + (Join-Path $target "SolidWorks.Interop.$_.dll")
}
$sources = Get-ChildItem (Join-Path $PSScriptRoot '*.cs') | ForEach-Object { $_.FullName }

& (Join-Path $net 'csc.exe') /nologo /target:library /platform:x64 "/out:$dll" /reference:System.Windows.Forms.dll $references $sources
if ($LASTEXITCODE -ne 0) { throw 'The add-in did not build. Copy the text above into the project chat.' }

# RegAsm warns that the add-in is unsigned. That is expected for a trial.
& $regasm $dll /codebase /nologo /silent
if ($LASTEXITCODE -ne 0) { throw 'Windows did not register the add-in. Copy the text above into the project chat.' }

New-Item $addinKey -Force | Out-Null
New-ItemProperty $addinKey -Name '(default)' -Value 0 -PropertyType DWord | Out-Null   # 0: do not load at startup
New-ItemProperty $addinKey -Name 'Title' -Value 'PDMLite trial' | Out-Null
New-ItemProperty $addinKey -Name 'Description' -Value 'Checks that file properties survive a round trip' | Out-Null

Write-Host 'Installed. Start SOLIDWORKS, open Tools > Add-Ins and tick "PDMLite trial".' -ForegroundColor Green
