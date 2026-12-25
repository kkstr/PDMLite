# Tests the add-in's code in a hidden SOLIDWORKS, with a temporary vault and new files only.
# It doesn't install anything. The menu and side panel are not covered.
# -Suite basic is the everyday round, edges the unusual cases, unusual those without nested assemblies and outside parts, and any other word only
# the unusual cases whose name has it.
param([int]$LimitSeconds = 2400, [string]$Suite = 'all')
$ErrorActionPreference = 'Stop'
# With SOLIDWORKS already open, the test would take over that session and close its files.
if (Get-Process SLDWORKS -ErrorAction SilentlyContinue) { throw 'Close SOLIDWORKS first.' }

# Each part in a SOLIDWORKS of its own. It keeps about 50 MB for every file that was opened and closed, also without PDMLite,
# and after 20 minutes it warned that memory was running out.
if ($Suite -eq 'all') {
    $failed = 0
    foreach ($part in 'basic', 'unusual', 'nested', 'outside') {
        Write-Host "== $part"
        & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -LimitSeconds $LimitSeconds -Suite $part
        if ($LASTEXITCODE -ne 0) { $failed++ }
    }
    Write-Host $(if ($failed) { "$failed OF 4 PARTS FAILED" } else { 'ALL PARTS PASSED' })
    exit $failed
}

$root = Split-Path (Split-Path $PSScriptRoot)
$build = Join-Path $root 'target\debug'
$swFolder = (Get-ItemProperty 'HKLM:\SOFTWARE\SolidWorks\SOLIDWORKS 2026\Setup').'SolidWorks Folder'
$interop = Join-Path $swFolder 'api\redist'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('pdmlite-test-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
$work = Join-Path $temp 'work'
New-Item $work -ItemType Directory | Out-Null

$references = 'sldworks', 'swconst' | ForEach-Object {
    Copy-Item (Join-Path $interop "SolidWorks.Interop.$_.dll") $temp
    '/reference:' + (Join-Path $temp "SolidWorks.Interop.$_.dll")
}
$sources = 'Helper.cs', 'CadFile.cs', 'VaultActions.cs', 'Relocator.cs', 'Library.cs', 'FileTree.cs', 'FileStatus.cs', 'Icons.cs', 'Theme.cs', 'Ui.cs', 'Windows.cs', 'Menu.cs', 'Exporter.cs', 'test\Driver.cs', 'test\Edges.cs', 'test\Nested.cs', 'test\Outside.cs' | ForEach-Object { Join-Path "$root\addin" $_ }
$driver = Join-Path $temp 'driver.exe'
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /main:PdmLite.Test.Driver "/out:$driver" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.Web.Extensions.dll $references $sources
if ($LASTEXITCODE -ne 0) { throw 'The test did not build.' }

$env:PDM_VAULT = Join-Path $temp 'vault'
$env:PDM_HELPER_SETTINGS = Join-Path $temp 'helper.json'
$started = @()
try {
    & "$build\pdm.exe" init | Out-Null
    # Made now, so that no password is ever written down. Both go in through standard input.
    $password = [Guid]::NewGuid().ToString('N')
    $password | & "$build\pdm.exe" password-set tester | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The password was not set.' }
    $log = Join-Path $temp 'server.log'
    $server = Start-Process "$build\pdm-server.exe" '--listen 127.0.0.1:0' -RedirectStandardOutput $log -WindowStyle Hidden -PassThru
    $started += $server
    for ($i = 0; $i -lt 100 -and -not (Select-String 'http://\S+' $log -Quiet); $i++) { Start-Sleep -Milliseconds 100 }
    $address = (Select-String 'http://\S+' $log).Matches[0].Value
    @{ server = $address; username = 'tester'; password = $password; folder = $work; computer = 'TEST-PC' } |
        ConvertTo-Json -Compress | & "$build\pdm-helper.exe" setup
    if ($LASTEXITCODE -ne 0) { throw 'Signing in failed.' }
    # For looking at what the vault recorded. It dies with this vault.
    $env:PDMLITE_TEST_SERVER = $address
    $env:PDMLITE_TEST_KEY = & "$build\pdm.exe" key-add READER --read-only --user tester | Select-Object -Last 1
    # The same user at a second computer, with a vault folder of its own.
    $settings = $env:PDM_HELPER_SETTINGS
    $env:PDM_HELPER_SETTINGS = $env:PDMLITE_TEST_OTHER = Join-Path $temp 'other.json'
    $elsewhere = Join-Path $temp 'work elsewhere'
    New-Item $elsewhere -ItemType Directory | Out-Null
    @{ server = $address; username = 'tester'; password = $password; folder = $elsewhere; computer = 'OTHER-PC' } |
        ConvertTo-Json -Compress | & "$build\pdm-helper.exe" setup | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Signing in at the second computer failed.' }
    $env:PDM_HELPER_SETTINGS = $settings

    $result = Join-Path $temp 'result.txt'
    $test = Start-Process $driver "`"$build\pdm-helper.exe`" `"$work`" `"$Suite`"" -RedirectStandardOutput $result -WindowStyle Hidden -PassThru
    $handle = $test.Handle   # without this, ExitCode stays empty
    if (-not $test.WaitForExit($LimitSeconds * 1000)) { $started += $test; Write-Host "Stopped after $LimitSeconds seconds" }
    Get-Content $result
}
finally {
    $started | Where-Object { -not $_.HasExited } | Stop-Process
    # Only this test can have started SOLIDWORKS, because it wasn't running before.
    for ($i = 0; $i -lt 30 -and (Get-Process SLDWORKS -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 }
    if (Get-Process SLDWORKS -ErrorAction SilentlyContinue) { Write-Host 'SOLIDWORKS, started by this test, is still running.' }
    Write-Host "Files are in $temp"
}
exit $test.ExitCode
