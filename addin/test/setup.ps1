# Tests that setup.ps1 leaves the installed add-in alone when the new one doesn't build. It works in a
# temporary folder, and needs neither SOLIDWORKS nor administrator rights.
$ErrorActionPreference = 'Stop'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('pdmlite-setup-test-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
try {
    # A copy of the repository with stand-ins for the programs and for the SOLIDWORKS files.
    $copy = Join-Path $temp 'repository'
    $release = Join-Path $copy 'target\release'
    $interop = Join-Path $temp 'solidworks'
    $installed = Join-Path $temp 'installed'
    New-Item (Join-Path $copy 'addin'), $release, $interop, $installed -ItemType Directory | Out-Null
    Copy-Item (Join-Path (Split-Path $PSScriptRoot) '*') (Join-Path $copy 'addin') -Include *.cs, setup.ps1
    'pdm-helper.exe', 'pdm-explorer.exe' | ForEach-Object { Set-Content (Join-Path $release $_) 'stand-in' }
    # Not real libraries, so the compiler refuses them.
    'sldworks', 'swconst', 'swpublished' | ForEach-Object { Set-Content (Join-Path $interop "SolidWorks.Interop.$_.dll") 'not a library' }
    $old = Join-Path $installed 'PdmLite.dll'
    Set-Content $old 'the add-in in use'

    $refused = $false
    try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $interop -TestTarget $installed | Out-Null }
    catch { $refused = "$_" -like '*did not build*' }
    if (-not $refused) { throw 'FAIL: the build was expected to fail.' }
    if ((Get-Content $old -ErrorAction SilentlyContinue) -ne 'the add-in in use') { throw 'FAIL: the installed add-in was removed.' }
    Write-Host 'PASS: a build that fails leaves the installed add-in as it was.'

    # Programs from before the source that is here are refused.
    $source = Join-Path $copy 'crates\helper\src'
    New-Item $source -ItemType Directory | Out-Null
    Set-Content (Join-Path $source 'main.rs') 'changed since'
    (Get-Item (Join-Path $source 'main.rs')).LastWriteTime = (Get-Date).AddMinutes(1)
    $refused = $false
    try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $interop -TestTarget $installed | Out-Null }
    catch { $refused = "$_" -like '*is older than main.rs*' }
    if (-not $refused) { throw 'FAIL: an out-of-date program was accepted.' }
    Write-Host 'PASS: out-of-date programs are refused.'
    Remove-Item (Join-Path $copy 'crates') -Recurse

    # The rest needs the real SOLIDWORKS files to build with, which are only where SOLIDWORKS is.
    $real = (Get-ItemProperty 'HKLM:\SOFTWARE\SolidWorks\SOLIDWORKS 2026\Setup' -ErrorAction SilentlyContinue).'SolidWorks Folder'
    if (-not $real) { Write-Host 'Left out, because SOLIDWORKS is not here: putting the old add-in back.'; return }
    New-Item (Join-Path $copy 'admin') -ItemType Directory | Out-Null
    Copy-Item (Join-Path (Split-Path (Split-Path $PSScriptRoot)) 'admin\*.cs') (Join-Path $copy 'admin')
    # A program that is running from the folder, as the Explorer menu can be.
    Copy-Item "$env:windir\System32\ping.exe" (Join-Path $installed 'running.exe')
    $running = Start-Process (Join-Path $installed 'running.exe') '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru
    try {
        $refused = $false
        try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed -TestFailure | Out-Null }
        catch { $refused = "$_" -like '*the one before is back*' }
        if (-not $refused) { throw 'FAIL: the installation was expected to fail.' }
        if ((Get-Content $old -ErrorAction SilentlyContinue) -ne 'the add-in in use') { throw 'FAIL: the old add-in is not back.' }
        Write-Host 'PASS: an installation that fails puts the old add-in back.'

        & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed | Out-Null
        if ((Get-Item $old).Length -lt 10000 -or -not (Test-Path (Join-Path $installed 'PdmLite.Admin.exe'))) { throw 'FAIL: the new add-in is not there.' }
        Write-Host 'PASS: the new add-in is put in place while a program of the old one runs.'

        # The old one is still running, so its folder could not be removed. The next installation must not take it for its own.
        $now = (Get-FileHash $old).Hash
        $refused = $false
        try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed -TestFailure | Out-Null }
        catch { $refused = "$_" -like '*failing on purpose*' }
        if (-not $refused) { throw 'FAIL: the installation was expected to fail on purpose.' }
        if (-not (Test-Path $old) -or (Get-FileHash $old).Hash -ne $now) { throw 'FAIL: the add-in that worked is not back.' }
        Write-Host 'PASS: what is left of an older one is not put back.'
        & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed | Out-Null
        if (-not (Test-Path $old) -or -not (Test-Path (Join-Path $installed 'pdm-helper.exe'))) { throw 'FAIL: the new add-in is not there, beside a leftover.' }
        Write-Host 'PASS: and a new add-in is put in place beside it.'
    }
    finally { $running | Stop-Process; $running.WaitForExit() }

    # Cut off halfway: the old one is aside, and nothing is in its place.
    & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed | Out-Null
    if (Get-ChildItem $temp -Directory -Filter 'installed.before*') { throw 'FAIL: older ones are not cleared away.' }
    Write-Host 'PASS: once nothing runs from them, older ones are cleared away.'
    Rename-Item $installed 'installed.before'
    $refused = $false
    try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed -TestFailure | Out-Null }
    catch { $refused = $true }
    if (-not $refused -or -not (Test-Path $old)) { throw 'FAIL: after a cut-off installation, the add-in is not back.' }
    Write-Host 'PASS: one that was cut off halfway is put right.'

    # Cut off while the new one was copied in: part of it is in its place, and the old one is aside.
    Copy-Item $installed (Join-Path $temp 'installed.before') -Recurse
    Remove-Item (Join-Path $installed 'pdm-helper.exe')
    try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget $installed -TestFailure | Out-Null }
    catch { }
    if (-not (Test-Path (Join-Path $installed 'pdm-helper.exe'))) { throw 'FAIL: half of an add-in was taken for the one in use.' }
    Write-Host 'PASS: half of one is replaced by the one that was aside.'

    # Where there was none, none comes back.
    $said = ''
    try { & (Join-Path $copy 'addin\setup.ps1') -SolidWorksFolder $real -TestTarget (Join-Path $temp 'fresh') -TestFailure | Out-Null }
    catch { $said = "$_" }
    if ($said -notlike '*failing on purpose*' -or $said -like '*is back*') { throw "FAIL: a first installation that fails said: $said" }
    Write-Host 'PASS: a first installation that fails does not say that an old one is back.'
}
finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }
