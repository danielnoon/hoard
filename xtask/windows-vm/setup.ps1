# Run once by the owner, in the machine's elevated PowerShell, from the setup drive
# (owner-steps.txt). Running it again does no harm.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this in an elevated PowerShell ("Terminal (Admin)").'
}
if ($env:USERNAME -ne 'vm') {
    throw "Run this signed in as the account vm, not $env:USERNAME."
}

Write-Host 'Adding the OpenSSH server (this can take some minutes)...'
$capability = 'OpenSSH.Server~~~~0.0.1.0'
if ((Get-WindowsCapability -Online -Name $capability).State -ne 'Installed') {
    Add-WindowsCapability -Online -Name $capability | Out-Null
}
# The first start writes sshd_config and the host's keys.
Start-Service sshd

# The key of an administrator is read from here, and only when no one else may write it.
# The accounts are named by their identifiers, which no language renames.
$keys = "$env:ProgramData\ssh\administrators_authorized_keys"
Get-Content "$PSScriptRoot\key.pub" | Set-Content -Path $keys -Encoding Ascii
icacls.exe $keys /inheritance:r /grant '*S-1-5-32-544:F' /grant '*S-1-5-18:F' | Out-Null
if ($LASTEXITCODE -ne 0) { throw "icacls failed with status $LASTEXITCODE" }

# No sign-in with a password. The lines go first: sshd takes the first value it reads,
# and a line after "Match" holds for that match alone.
$config = "$env:ProgramData\ssh\sshd_config"
$rest = Get-Content $config |
    Where-Object { $_ -notmatch '^\s*(PasswordAuthentication|KbdInteractiveAuthentication)\s' }
@('PasswordAuthentication no', 'KbdInteractiveAuthentication no') + $rest |
    Set-Content -Path $config -Encoding Ascii

if (-not (Test-Path 'HKLM:\SOFTWARE\OpenSSH')) {
    New-Item -Path 'HKLM:\SOFTWARE\OpenSSH' | Out-Null
}
New-ItemProperty -Path 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -PropertyType String -Force `
    -Value "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" | Out-Null

# QEMU's network counts as public in Windows, where the installed rule is closed.
$rule = 'OpenSSH-Server-In-TCP'
if (Get-NetFirewallRule -Name $rule -ErrorAction SilentlyContinue) {
    Set-NetFirewallRule -Name $rule -Profile Any -Enabled True
} else {
    New-NetFirewallRule -Name $rule -DisplayName 'OpenSSH Server (sshd)' -Direction Inbound `
        -Protocol TCP -LocalPort 22 -Action Allow -Profile Any | Out-Null
}

Set-Service -Name sshd -StartupType Automatic
Restart-Service sshd

# A machine that sleeps answers no one.
powercfg.exe /hibernate off
powercfg.exe /change standby-timeout-ac 0
powercfg.exe /change standby-timeout-dc 0

# Windows encrypts the disk by itself. The owner turned that off on 2026-12-28
# (docs/design/tooling.md): it slows builds, and losing the TPM's state would lock it.
New-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\BitLocker' `
    -Name PreventDeviceEncryption -PropertyType DWord -Value 1 -Force | Out-Null
if ((Get-BitLockerVolume -MountPoint 'C:').VolumeStatus -ne 'FullyDecrypted') {
    Disable-BitLocker -MountPoint 'C:' | Out-Null
}

Write-Host 'Done. Shut Windows down from the Start menu.'
