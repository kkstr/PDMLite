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
}
finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }
