# Tests the quiet check-in that other programs use, against a temporary vault. It needs no SOLIDWORKS, and leaves an open
# one alone, so it can't say anything about parts: run.ps1 does. Run cargo build first.
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot)
$build = Join-Path $root 'target\debug'
$interop = Join-Path (Get-ItemProperty 'HKLM:\SOFTWARE\SolidWorks\SOLIDWORKS 2026\Setup').'SolidWorks Folder' 'api\redist'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('pdmlite-quiet-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
$programs = Join-Path $temp 'programs'
$work = Join-Path $temp 'work'
New-Item $programs, "$work\Hardware\Nuts & Washers" -ItemType Directory | Out-Null
$references = 'sldworks', 'swconst' | ForEach-Object {
    Copy-Item (Join-Path $interop "SolidWorks.Interop.$_.dll") $programs
    '/reference:' + (Join-Path $programs "SolidWorks.Interop.$_.dll")
}
$sources = 'Helper.cs', 'CadFile.cs', 'VaultActions.cs', 'Relocator.cs', 'Library.cs', 'FileTree.cs', 'FileStatus.cs', 'Icons.cs', 'Theme.cs', 'Ui.cs', 'Windows.cs', 'Menu.cs' | ForEach-Object { Join-Path "$root\addin" $_ }
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 "/out:$programs\PdmLite.Menu.exe" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.Web.Extensions.dll $references $sources
if ($LASTEXITCODE -ne 0) { throw 'The program did not build.' }
Copy-Item "$build\pdm-helper.exe" $programs

$failed = 0
function Check($what, $good, $detail) {
    if (-not $good) { $script:failed++ }
    Write-Host ("{0} {1}{2}" -f $(if ($good) { 'PASS' } else { 'FAIL' }), $what, $(if ($good) { '' } else { ": $detail" }))
}
function Quiet($arguments, $request) {
    $start = New-Object Diagnostics.ProcessStartInfo "$programs\PdmLite.Menu.exe", $arguments
    $start.UseShellExecute = $false; $start.RedirectStandardInput = $true; $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $run = [Diagnostics.Process]::Start($start)
    $bytes = [Text.Encoding]::UTF8.GetBytes($request)
    $run.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length); $run.StandardInput.Close()
    $text = $run.StandardOutput.ReadToEnd()
    if (-not $run.WaitForExit(60000)) { $run.Kill(); throw 'It did not end.' }
    $text | ConvertFrom-Json
}

$before = $env:PDM_VAULT, $env:PDM_HELPER_SETTINGS
$env:PDM_VAULT = Join-Path $temp 'vault'
$env:PDM_HELPER_SETTINGS = Join-Path $temp 'helper.json'
$server = $null
try {
    & "$build\pdm.exe" init | Out-Null
    $password = [Guid]::NewGuid().ToString('N')
    $password | & "$build\pdm.exe" password-set tester | Out-Null
    $log = Join-Path $temp 'server.log'
    $server = Start-Process "$build\pdm-server.exe" '--listen 127.0.0.1:0' -RedirectStandardOutput $log -WindowStyle Hidden -PassThru
    for ($i = 0; $i -lt 100 -and -not (Select-String 'http://\S+' $log -Quiet); $i++) { Start-Sleep -Milliseconds 100 }
    $address = (Select-String 'http://\S+' $log).Matches[0].Value
    @{ server = $address; username = 'tester'; password = $password; folder = $work; computer = 'TEST-PC' } |
        ConvertTo-Json -Compress | & "$build\pdm-helper.exe" setup | Out-Null

    $file = "$work\Hardware\Nuts & Washers\SHS 50.sldlfp"
    Set-Content $file 'one'
    $comment = 'From a program: ' + [char]0xD8 + '10'
    $answer = Quiet "--quiet check-in `"$file`"" (@{ comment = $comment } | ConvertTo-Json -Compress)
    Check 'a new file is added' ($null -ne $answer.ok) $answer.error
    $about = (& "$build\pdm-helper.exe" status $file | ConvertFrom-Json).ok
    Check 'in the folder it lies in' ($about.file.folder -eq 'Hardware/Nuts & Washers') $about.file.folder
    Check 'and is read-only' (Get-Item $file).IsReadOnly ''
    $versions = @((& "$build\pdm-helper.exe" details 'SHS 50.sldlfp' | ConvertFrom-Json).ok.versions)
    Check 'with its comment' ($versions[0].comment -like 'From a program*') $versions[0].comment

    $answer = Quiet "--quiet check-in `"$file`"" '{}'
    Check 'one that is not checked out is refused' ($answer.error -like '*not checked out*') "$answer"
    & "$build\pdm-helper.exe" check-out $file | Out-Null
    Set-Content $file 'two'
    $answer = Quiet "--quiet check-in `"$file`"" '{}'
    Check 'a changed one gets its next version' ((& "$build\pdm-helper.exe" status $file | ConvertFrom-Json).ok.file.latest_version -eq 2) "$answer"
    Check 'other actions are refused' ((Quiet "--quiet release `"$file`"" '{}').error -like 'Use:*') ''
    Check 'a request that makes no sense is refused' ((Quiet "--quiet check-in `"$file`"" '{').error -like '*made no sense*') ''
    '{"confirmed":true}' | & "$build\pdm-helper.exe" sign-out | Out-Null
    Check 'signed out, it says so' ((Quiet "--quiet check-in `"$file`"" '{}').signed_out -eq $true) ''
}
finally {
    if ($server -and -not $server.HasExited) { $server | Stop-Process }
    $env:PDM_VAULT, $env:PDM_HELPER_SETTINGS = $before
    Get-ChildItem $temp -Recurse -File | ForEach-Object { $_.IsReadOnly = $false }
    Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host $(if ($failed) { "FAIL: $failed" } else { 'All passed' })
exit $failed
