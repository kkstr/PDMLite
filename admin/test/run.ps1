# Builds PDM Admin with a made-up vault in memory, checks what it does, and draws it to pictures. Nothing is shown on
# the screen, and no server or helper is needed.
param(
    [string]$Out = (Join-Path ([IO.Path]::GetTempPath()) 'pdmlite-admin-pictures'),
    # Written as one word, because a list can't be passed with powershell -File.
    [string]$Scales = '100 125 150 175 200',
    # Where Ui.cs, Theme.cs and Icons.cs are.
    [string]$Shared = '',
    [switch]$NoPictures
)
$ErrorActionPreference = 'Stop'
$admin = Split-Path $PSScriptRoot
if (-not $Shared) { $Shared = Join-Path (Split-Path $admin) 'addin' }
$temp = Join-Path ([IO.Path]::GetTempPath()) ('pdmlite-admin-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item $temp -ItemType Directory | Out-Null
try {
    $csc = "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    $sources = @('Icons.cs', 'Theme.cs', 'Ui.cs' | ForEach-Object { Join-Path $Shared $_ })
    $sources += @(Get-ChildItem $admin -Filter *.cs | ForEach-Object { $_.FullName })
    $sources += @(Get-ChildItem $PSScriptRoot -Filter *.cs | ForEach-Object { $_.FullName })
    & $csc /nologo /platform:x64 /target:winexe /warnaserror+ /main:PdmLite.Test.Program "/out:$temp\admin-test.exe" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.Web.Extensions.dll /reference:System.Xml.dll /reference:System.Xml.Linq.dll $sources
    if ($LASTEXITCODE -ne 0) { throw 'PDM Admin did not build.' }

    & $csc /nologo /platform:x64 /warnaserror+ "/out:$temp\fake-api.exe" /reference:System.Web.Extensions.dll (Join-Path $PSScriptRoot 'fake\FakeApi.cs')
    if ($LASTEXITCODE -ne 0) { throw 'The stand-in helper did not build.' }

    # The checks and each scale run side by side.
    $jobs = @('check')
    if (-not $NoPictures) { $jobs += @($Scales -split '[ ,]+' | ForEach-Object { "draw `"$Out`" $_" }) }
    $runs = @()
    for ($i = 0; $i -lt $jobs.Count; $i++) {
        $run = Start-Process "$temp\admin-test.exe" $jobs[$i] -RedirectStandardOutput "$temp\$i.txt" -RedirectStandardError "$temp\$i.err" -PassThru
        $null = $run.Handle   # without this, ExitCode stays empty
        $runs += $run
    }
    $failed = 0
    for ($i = 0; $i -lt $runs.Count; $i++) {
        if (-not $runs[$i].WaitForExit(180000)) { $runs[$i] | Stop-Process; Write-Host "$($jobs[$i]): took too long"; $failed++ }
        elseif ($runs[$i].ExitCode -ne 0) { $failed++ }
        Write-Host "$($jobs[$i] -replace ' ".*"', ''):"
        Get-Content "$temp\$i.txt", "$temp\$i.err"
    }
    if (-not $NoPictures) { Write-Host "Pictures are in $Out" }
    exit $failed
}
finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }
