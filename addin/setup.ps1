# Builds the PDMLite add-in with the C# compiler built into Windows and registers it with SOLIDWORKS.
# Install.cmd and Uninstall.cmd run this. It needs administrator rights.
param(
    [switch]$Uninstall,
    # Only needed if SOLIDWORKS is not found: the folder that contains SLDWORKS.exe.
    [string]$SolidWorksFolder,
    # For test\setup.ps1 only: installs into this folder, without touching Windows or SOLIDWORKS.
    [string]$TestTarget,
    [switch]$TestFailure
)
$ErrorActionPreference = 'Stop'

$guid = '{3E1D6F0B-94C7-4E0A-8B52-7F6A2C9D1E58}'   # the same as AddinGuid in Addin.cs
$target = if ($TestTarget) { $TestTarget } else { Join-Path $env:ProgramFiles 'PDMLite' }
$dll = Join-Path $target 'PdmLite.dll'
$explorer = Join-Path $target 'pdm-explorer.exe'
$tray = Join-Path $target 'PdmLite.Admin.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'PDM Admin.lnk'
$addinKey = "HKLM:\SOFTWARE\SolidWorks\Addins\$guid"
$net = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319'
$regasm = Join-Path $net 'RegAsm.exe'

function Find-Interop([string]$folder) {
    foreach ($sub in 'api\redist', '') {
        $candidate = Join-Path $folder $sub
        if (Test-Path (Join-Path $candidate 'SolidWorks.Interop.sldworks.dll')) { return $candidate }
    }
}

# Started by File Explorer, so that it runs as the signed-in user and without administrator rights.
function Start-AsUser([string]$program) { & "$env:windir\explorer.exe" $program }

# The program by the clock is asked to leave, so that nothing unsaved in PDM Admin is lost.
function Stop-Tray {
    $running = @(Get-Process PdmLite.Admin -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $tray })
    if (-not $running) { return }
    & $tray --exit
    foreach ($process in $running) {
        if (-not $process.WaitForExit(30000)) {
            throw 'PDMLite by the clock did not close. Right-click its icon, choose Exit, and run this again.'
        }
    }
}

# The installed folder while a new one takes its place. It is put back if that fails, and only if this run moved it there.
$before = $null

# Those of earlier installations, the one with the newest add-in first. A folder's own time changes when files are removed from it.
function Get-Before {
    $name = [regex]::Escape((Split-Path $target -Leaf))
    @(Get-ChildItem (Split-Path $target) -Directory -Force | Where-Object { $_.Name -match "^$name\.before\d*$" } |
        Sort-Object { (Get-Item (Join-Path $_.FullName 'PdmLite.dll') -ErrorAction SilentlyContinue).LastWriteTime } -Descending)
}

# Whether a folder has what the add-in can't do without.
function Test-Complete([string]$folder) {
    (Test-Path (Join-Path $folder 'PdmLite.dll')) -and (Test-Path (Join-Path $folder 'pdm-helper.exe'))
}

# What a program still runs from stays.
function Remove-Before { Get-Before | ForEach-Object { Remove-Item $_.FullName -Recurse -Force -ErrorAction SilentlyContinue } }

function Remove-Addin([switch]$Keep) {
    Stop-Tray
    # Only the copy that was installed. It is safe to stop at any moment.
    Get-Process pdm-explorer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $explorer } |
        ForEach-Object { $_ | Stop-Process -Force; $_.WaitForExit() }
    if (-not $TestTarget) {
        if (Test-Path $dll) { & $regasm $dll /unregister /nologo /silent }
        if (Test-Path $addinKey) { Remove-Item $addinKey -Recurse }
        if (Test-Path $shortcut) { Remove-Item $shortcut }
    }
    if (-not (Test-Path $target)) { return }
    # Those of earlier installations are kept until the new one is in place, and then one may be in use still.
    $free = "$target.before"
    for ($i = 2; Test-Path $free; $i++) { $free = "$target.before$i" }
    # Moved first, because that is all or nothing, also while a program in it is running. Deleting would stop halfway.
    Move-Item $target $free
    $script:before = $free
    if (-not $Keep) { Remove-Before }
}

function Register-Addin {
    # RegAsm warns that the add-in is unsigned. That is expected, because it was built on this PC.
    & $regasm $dll /codebase /nologo /silent
    if ($LASTEXITCODE -ne 0) { throw 'Windows did not register the add-in. Copy the text above into the chat with Claude.' }
    New-Item $addinKey -Force | Out-Null
    New-ItemProperty $addinKey -Name '(default)' -Value 1 -PropertyType DWord | Out-Null   # 1: load at startup
    New-ItemProperty $addinKey -Name 'Title' -Value 'PDMLite' | Out-Null
    New-ItemProperty $addinKey -Name 'Description' -Value 'Check-in, check-out and release in the PDMLite vault' | Out-Null

    # The way back to it after Exit.
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    $link.TargetPath = $tray
    $link.Arguments = '--open'
    $link.WorkingDirectory = $target
    $link.Description = 'The PDMLite icon by the clock, and the administration of the vault'
    $link.Save()
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$admin = [Security.Principal.WindowsBuiltInRole]::Administrator
if (-not $TestTarget -and -not ([Security.Principal.WindowsPrincipal]$identity).IsInRole($admin)) {
    throw 'Administrator rights are needed. Right-click the .cmd file and choose "Run as administrator".'
}
if (-not $TestTarget -and (Get-Process SLDWORKS -ErrorAction SilentlyContinue)) { throw 'Close SOLIDWORKS first, then run this again.' }

if ($Uninstall) {
    Stop-Tray
    if (-not $TestTarget) { Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'PDMLite.Admin' -ErrorAction SilentlyContinue }
    if (Test-Path $explorer) {
        Get-Process pdm-explorer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $explorer } | Stop-Process -Force
        Start-Process $explorer '--remove' -Wait
    }
    Remove-Addin
    Write-Host 'The add-in is removed. Your working folder and settings were left alone.' -ForegroundColor Green
    return
}

$built = 'pdm-helper.exe', 'pdm-explorer.exe' | ForEach-Object { Join-Path (Split-Path $PSScriptRoot) "target\release\$_" }
if ($built | Where-Object { -not (Test-Path $_) }) { throw 'Build the programs first. In the PDMLite folder, run: cargo build --release' }
# Cargo builds them again whenever one of these changes, so an older program was not built from what is here.
$root = Split-Path $PSScriptRoot
$changed = @('crates\helper\src', 'crates\working\src', 'crates\vault\src' | ForEach-Object { Join-Path $root $_ } | Where-Object { Test-Path $_ } |
    ForEach-Object { Get-ChildItem $_ -Recurse -File }) + @(Get-Item (Join-Path $root 'Cargo.lock') -ErrorAction SilentlyContinue)
$newest = $changed | Sort-Object LastWriteTime | Select-Object -Last 1
foreach ($program in $built) {
    if ($newest -and (Get-Item $program).LastWriteTime -lt $newest.LastWriteTime) {
        throw "$(Split-Path $program -Leaf) is older than $($newest.Name). In the PDMLite folder, run: cargo build --release"
    }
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

# Everything is built aside first, so that a failure leaves the installed add-in as it is.
$staging = Join-Path ([IO.Path]::GetTempPath()) ('pdmlite-setup-' + [Guid]::NewGuid().ToString('N'))
New-Item $staging -ItemType Directory | Out-Null
try {
    Copy-Item $built $staging
    $references = 'sldworks', 'swconst', 'swpublished' | ForEach-Object {
        Copy-Item (Join-Path $interop "SolidWorks.Interop.$_.dll") $staging
        '/reference:' + (Join-Path $staging "SolidWorks.Interop.$_.dll")
    }
    $sources = Get-ChildItem (Join-Path $PSScriptRoot '*') -Include '*.cs' -Exclude 'Tray.cs' | ForEach-Object { $_.FullName }
    $menuSources = 'Helper.cs', 'CadFile.cs', 'VaultActions.cs', 'Relocator.cs', 'Library.cs', 'FileTree.cs', 'FileStatus.cs', 'Icons.cs', 'Theme.cs', 'Ui.cs', 'Windows.cs', 'Menu.cs' | ForEach-Object { Join-Path $PSScriptRoot $_ }

    $references += 'System.Windows.Forms.dll', 'System.Drawing.dll', 'System.Web.Extensions.dll' | ForEach-Object { "/reference:$_" }
    & (Join-Path $net 'csc.exe') /nologo /target:library /platform:x64 "/out:$(Join-Path $staging 'PdmLite.dll')" $references $sources
    if ($LASTEXITCODE -ne 0) { throw 'The add-in did not build. Copy the text above into the chat with Claude.' }
    $traySources = @($menuSources | Where-Object { (Split-Path $_ -Leaf) -ne 'Menu.cs' }) + (Join-Path $PSScriptRoot 'Account.cs') + (Join-Path $PSScriptRoot 'Tray.cs') +
        @(Get-ChildItem (Join-Path (Split-Path $PSScriptRoot) 'admin\*.cs') | ForEach-Object { $_.FullName })
    $trayReferences = $references + ('System.Xml.dll', 'System.Xml.Linq.dll' | ForEach-Object { "/reference:$_" })
    & (Join-Path $net 'csc.exe') /nologo /target:winexe /platform:x64 "/out:$(Join-Path $staging 'PdmLite.Admin.exe')" $trayReferences $traySources
    if ($LASTEXITCODE -ne 0) { throw 'The program by the clock did not build. Copy the text above into the chat with Claude.' }
    & (Join-Path $net 'csc.exe') /nologo /target:winexe /platform:x64 "/out:$(Join-Path $staging 'PdmLite.Menu.exe')" $references $menuSources
    if ($LASTEXITCODE -ne 0) { throw 'The Explorer menu did not build. Copy the text above into the chat with Claude.' }

    # An installation that was cut off halfway left the old one aside, and nothing or only a part of one in its place.
    if (-not (Test-Complete $target)) {
        $aside = Get-Before | Where-Object { Test-Complete $_.FullName } | Select-Object -First 1
        if ($aside) {
            if (Test-Path $target) { Remove-Item $target -Recurse -Force }
            Move-Item $aside.FullName $target
        }
    }
    $had = Test-Path $dll
    # Copied beside its place first and then moved in, so that there is never a half of one there.
    $new = "$target.new"
    try {
        if (Test-Path $new) { Remove-Item $new -Recurse -Force }
        New-Item $new -ItemType Directory | Out-Null
        Copy-Item (Join-Path $staging '*') $new
        Remove-Addin -Keep
        Move-Item $new $target
        if ($TestFailure) { throw 'failing on purpose' }
        if (-not $TestTarget) { Register-Addin }
    }
    catch {
        $why = $_
        if (-not $had) { throw "The add-in could not be installed. $why" }
        try {
            if ($before) {
                if (Test-Path $target) { Remove-Item $target -Recurse -Force }
                Move-Item $before $target
            }
            if (-not $TestTarget) {
                Register-Addin
                Start-AsUser $explorer
                Start-AsUser $tray
            }
        }
        catch {
            $kept = if ($before -and (Test-Path $before)) { $before } else { $target }
            throw "The new version could not be put in place, and the one before could not be put back as it was: $_ " +
                "It is in $kept. Run this again. What failed first: $why"
        }
        throw "The new version could not be put in place, so the one before is back. $why"
    }
    # What is still running from one goes with a later installation.
    Remove-Before
}
finally {
    Remove-Item $staging -Recurse -Force -ErrorAction SilentlyContinue
    if ($new) { Remove-Item $new -Recurse -Force -ErrorAction SilentlyContinue }
}
if ($TestTarget) { return }

Start-AsUser $explorer
Start-AsUser $tray
Write-Host 'Installed. Start SOLIDWORKS and look for Tools > PDMLite, and for PDMLite under This PC in File Explorer.' -ForegroundColor Green
