# Keeps the Linux system inside Windows (WSL) running while you are signed in, because Windows stops it when nothing
# uses it, and the PDMLite server with it. Run once in PowerShell. To undo it: -Remove
param([string]$Distribution = 'Ubuntu', [switch]$Remove)
$ErrorActionPreference = 'Stop'
$name = 'PDMLite keep WSL running'
if ($Remove) {
    Unregister-ScheduledTask $name -Confirm:$false
    Write-Host 'Removed. WSL stops by itself after the next restart.'
    return
}
$me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction 'conhost.exe' "--headless wsl.exe -d $Distribution --exec sleep infinity"
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries `
    -DontStopIfGoingOnBatteries -RestartCount 10 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask $name -Action $action -Trigger (New-ScheduledTaskTrigger -AtLogOn -User $me) -Settings $settings -Force | Out-Null
Start-ScheduledTask $name
Write-Host "Done. $Distribution now starts when you sign in and stays running."
