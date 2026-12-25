# Tests the add-in's code in a hidden SOLIDWORKS, with a temporary vault and new files only.
# It doesn't install anything. The menu and side panel are not covered.
# -Suite basic is the everyday round, edges the unusual cases, unusual those without nested assemblies and outside parts, and any other word only
# the unusual cases whose name has it.
# SOLIDWORKS is stopped, and the test fails, when it takes more than MostGB or less than LeastFreeGB can still be committed. Some
# cases take it close to 10 GB by themselves, and it crashed at 14.
param([int]$LimitSeconds = 2400, [string]$Suite = 'all', [double]$MostGB = 12, [double]$LeastFreeGB = 8)
$ErrorActionPreference = 'Stop'
# With SOLIDWORKS already open, the test would take over that session and close its files.
if (Get-Process SLDWORKS -ErrorAction SilentlyContinue) { throw 'Close SOLIDWORKS first.' }

# Each part in a SOLIDWORKS of its own. It keeps memory for every file that was opened and closed, also without PDMLite,
# and after 20 minutes it warned that memory was running out. The cases with nested assemblies and with outside parts open the
# most, and in one session each took it past 12 GB, so they are shared out too.
$shares = @{ nested = 2; outside = 4 }
if ($Suite -eq 'all' -or $shares[$Suite]) {
    $parts = if ($Suite -eq 'all') { 'basic', 'unusual', 'nested', 'outside' } else { 1..$shares[$Suite] | ForEach-Object { "$Suite $_/$($shares[$Suite])" } }
    $failed = 0
    foreach ($part in $parts) {
        Write-Host "== $part"
        & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -LimitSeconds $LimitSeconds -Suite "$part" -MostGB $MostGB -LeastFreeGB $LeastFreeGB
        if ($LASTEXITCODE -ne 0) { $failed++ }
    }
    Write-Host $(if ($failed) { "$failed OF $($parts.Count) PARTS FAILED" } else { 'ALL PARTS PASSED' })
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
$sources = 'Helper.cs', 'CadFile.cs', 'VaultActions.cs', 'Relocator.cs', 'Library.cs', 'FileTree.cs', 'FileStatus.cs', 'Icons.cs', 'Theme.cs', 'Ui.cs', 'Windows.cs', 'Menu.cs', 'Exporter.cs', 'TitleBlocks.cs', 'test\Driver.cs', 'test\Edges.cs', 'test\Nested.cs', 'test\Outside.cs' | ForEach-Object { Join-Path "$root\addin" $_ }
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
    $started += $test

    # What the test says is shown as it goes, so that a crash shows the case it came in. And SOLIDWORKS is stopped before it
    # takes the memory that the rest of the PC needs.
    $case = $Suite
    $shown = 0
    function Show-New {
        if (-not (Test-Path $result)) { return }
        $stream = [IO.File]::Open($result, 'Open', 'Read', 'ReadWrite')
        try {
            [void]$stream.Seek($script:shown, 'Begin')
            $bytes = New-Object byte[] ($stream.Length - $script:shown)
            $read = $stream.Read($bytes, 0, $bytes.Length)
        }
        finally { $stream.Dispose() }
        # Whole lines only.
        $end = if ($read) { [Array]::LastIndexOf($bytes, [byte]10, $read - 1) } else { -1 }
        if ($end -lt 0) { return }
        foreach ($line in [Text.Encoding]::Default.GetString($bytes, 0, $end) -split "`n") {
            $line = $line.TrimEnd("`r")
            if ($line.StartsWith('== ')) { $script:case = $line.Substring(3) }
            Write-Host $line
        }
        $script:shown += $end + 1
    }
    $memory = Join-Path $temp 'memory.log'
    $solidWorks = Join-Path $temp 'solidworks.pid'
    $time = [Diagnostics.Stopwatch]::StartNew()
    while (-not $test.WaitForExit(2000)) {
        Show-New
        if ($time.Elapsed.TotalSeconds -gt $LimitSeconds) { Write-Host "Stopped after $LimitSeconds seconds, in $case"; $stopped = $true; break }
        $id = Get-Content $solidWorks -ErrorAction SilentlyContinue
        $process = if ($id) { Get-Process -Id $id -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -eq 'SLDWORKS' } }
        if (-not $process) { continue }
        $taken = $process.PrivateMemorySize64 / 1GB
        $free = (Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory / 1MB
        Add-Content $memory ('{0:HH:mm:ss} SOLIDWORKS {1:N2} GB, free {2:N1} GB, {3}' -f (Get-Date), $taken, $free, $case)
        if ($taken -gt $MostGB -or $free -lt $LeastFreeGB) {
            Stop-Process -Id $process.Id -Force
            Write-Host ('FAIL   [{0}] SOLIDWORKS was stopped: it had {1:N1} GB, and {2:N1} GB was free' -f $case, $taken, $free)
            $stopped = $true
            break
        }
    }
    Show-New
}
finally {
    $started | Where-Object { -not $_.HasExited } | Stop-Process
    # Only this test can have started SOLIDWORKS, because it wasn't running before.
    for ($i = 0; $i -lt 30 -and (Get-Process SLDWORKS -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 }
    if (Get-Process SLDWORKS -ErrorAction SilentlyContinue) { Write-Host 'SOLIDWORKS, started by this test, is still running.' }
    Write-Host "Files are in $temp"
}
if ($stopped) { exit 3 }
exit $test.ExitCode
