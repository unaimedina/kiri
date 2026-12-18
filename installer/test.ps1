<#
.SYNOPSIS
Installs, upgrades and uninstalls Kiri's MSI for the current user and checks
the result. CI runs it on every build.

.DESCRIPTION
Quiet installs never start Kiri, so the shell itself does not run. The test
changes the current user's Kiri install, its Start menu shortcut and the
"Start with Windows" (HKCU Run) value named Kiri, so it refuses to run outside
CI unless -Force is given. Never run it on a machine where Kiri is in use.

Steps:
1. Install -Msi: files, shortcut, HKCU\Software\Kiri, one product registered
   with its publisher and links.
2. Install -UpgradeMsi (a newer version): one product, the newer version, and
   the Run value kept.
3. Install -Msi again: refused as a downgrade.
4. Uninstall while a process runs from kiri.exe: the installer ends it, every
   file, the shortcut, the registry values and the Run value are gone.

.PARAMETER Msi
The MSI under test.

.PARAMETER UpgradeMsi
The same build with a higher version (build.ps1 -Version).

.PARAMETER LogDir
Where msiexec logs go. Defaults to a temp folder.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Msi,
    [Parameter(Mandatory = $true)][string]$UpgradeMsi,
    [string]$LogDir,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if (-not $env:CI -and -not $Force) {
    throw 'This test installs and uninstalls Kiri for the current user. Run it in CI, or pass -Force on a throwaway machine.'
}

$Msi = (Resolve-Path -LiteralPath $Msi).Path
$UpgradeMsi = (Resolve-Path -LiteralPath $UpgradeMsi).Path
if (-not $LogDir) { $LogDir = Join-Path ([IO.Path]::GetTempPath()) 'kiri-msi-test' }
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

$wxs = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'kiri.wxs') -Raw
if ($wxs -notmatch 'UpgradeCode="([0-9A-Fa-f-]{36})"') { throw 'No UpgradeCode in kiri.wxs.' }
$upgradeCode = '{' + $Matches[1].ToUpperInvariant() + '}'

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\Kiri'
$exe = Join-Path $installDir 'kiri.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Kiri.lnk'
$kiriKey = 'HKCU:\Software\Kiri'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

$failures = New-Object System.Collections.Generic.List[string]
function Check([bool]$ok, [string]$what) {
    if ($ok) { Write-Host "  ok   $what" }
    else { Write-Host "  FAIL $what"; $failures.Add($what) }
}

function Invoke-Msiexec([string]$arguments, [string]$log) {
    $logPath = Join-Path $LogDir $log
    $process = Start-Process -FilePath msiexec.exe -ArgumentList "$arguments /qn /norestart /l*v `"$logPath`"" -Wait -PassThru
    Write-Host "msiexec $arguments -> $($process.ExitCode) (log: $logPath)"
    return $process.ExitCode
}

# Windows Installer's automation interface has no type library for PowerShell to bind.
$installer = New-Object -ComObject WindowsInstaller.Installer
function Get-Products {
    $list = $installer.GetType().InvokeMember('RelatedProducts', 'GetProperty', $null, $installer, @($upgradeCode))
    $count = $list.GetType().InvokeMember('Count', 'GetProperty', $null, $list, $null)
    $codes = @()
    for ($i = 0; $i -lt $count; $i++) {
        $codes += $list.GetType().InvokeMember('Item', 'GetProperty', $null, $list, @($i))
    }
    return , $codes
}
function Get-ProductInfo([string]$code, [string]$name) {
    return $installer.GetType().InvokeMember('ProductInfo', 'GetProperty', $null, $installer, @($code, $name))
}
function Get-MsiVersion([string]$path) {
    $db = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($path, 0))
    $view = $db.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $db, @("SELECT Value FROM Property WHERE Property = 'ProductVersion'"))
    [void]$view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null)
    $record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)
    $version = $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @(1))
    [void]$view.GetType().InvokeMember('Close', 'InvokeMethod', $null, $view, $null)
    return $version
}
function Get-RegValue([string]$key, [string]$name) {
    $item = Get-ItemProperty -LiteralPath $key -Name $name -ErrorAction SilentlyContinue
    if ($null -eq $item) { return $null }
    return $item.$name
}

$version = Get-MsiVersion $Msi
$upgradeVersion = Get-MsiVersion $UpgradeMsi
if ([version]$upgradeVersion -le [version]$version) {
    throw "UpgradeMsi ($upgradeVersion) must be newer than Msi ($version)."
}
if ((Get-Products).Count -ne 0) { throw 'Kiri is already installed for this user.' }

Write-Host "1. Install $version"
Check ((Invoke-Msiexec "/i `"$Msi`"" 'install.log') -eq 0) 'install succeeds'
Check (Test-Path -LiteralPath $exe -PathType Leaf) "kiri.exe in $installDir"
Check (Test-Path -LiteralPath (Join-Path $installDir 'LICENSE') -PathType Leaf) 'LICENSE installed'
Check ((Get-RegValue $kiriKey 'InstallDir') -eq "$installDir\") 'HKCU\Software\Kiri\InstallDir is the install folder'
Check (Test-Path -LiteralPath $shortcut -PathType Leaf) 'Start menu shortcut'
if (Test-Path -LiteralPath $shortcut) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    Check ($link.TargetPath -eq $exe) "shortcut targets kiri.exe ($($link.TargetPath))"
}
$products = Get-Products
Check ($products.Count -eq 1) 'one Kiri product registered'
if ($products.Count -ge 1) {
    $code = $products[0]
    Check ((Get-ProductInfo $code 'VersionString') -eq $version) "registered version $version"
    Check ((Get-ProductInfo $code 'Publisher') -eq 'Unai Medina') 'publisher'
    Check ((Get-ProductInfo $code 'HelpLink') -eq 'https://github.com/unaimedina/kiri') 'help link'
    Check ((Get-ProductInfo $code 'URLInfoAbout') -eq 'https://github.com/unaimedina/kiri') 'about link'
    Check ((Get-ProductInfo $code 'InstallLocation') -eq "$installDir\") 'install location'
    Check ((Get-ProductInfo $code 'AssignmentType') -eq '0') 'installed per user'
}
Check (@(Get-Process -Name kiri -ErrorAction SilentlyContinue).Count -eq 0) 'a quiet install does not start Kiri'

# What the app writes for "Start with Windows" (autostart.rs).
New-Item -Path $runKey -Force | Out-Null
Set-ItemProperty -LiteralPath $runKey -Name 'Kiri' -Value "$exe "

Write-Host "2. Upgrade to $upgradeVersion"
Check ((Invoke-Msiexec "/i `"$UpgradeMsi`"" 'upgrade.log') -eq 0) 'upgrade succeeds'
$products = Get-Products
Check ($products.Count -eq 1) 'still one Kiri product registered'
if ($products.Count -ge 1) {
    Check ((Get-ProductInfo $products[0] 'VersionString') -eq $upgradeVersion) "registered version $upgradeVersion"
}
Check (Test-Path -LiteralPath $exe -PathType Leaf) 'kiri.exe still installed'
Check ($null -ne (Get-RegValue $runKey 'Kiri')) 'an upgrade keeps the Start with Windows value'

Write-Host "3. Downgrade to $version"
$code = Invoke-Msiexec "/i `"$Msi`"" 'downgrade.log'
Check ($code -ne 0) "a downgrade is refused (exit code $code)"
$products = Get-Products
if ($products.Count -ge 1) {
    Check ((Get-ProductInfo $products[0] 'VersionString') -eq $upgradeVersion) "still $upgradeVersion"
}

Write-Host '4. Uninstall while kiri.exe runs'
# A taskbar watchdog that waits on a long-lived parent keeps kiri.exe in use
# without starting the shell. Its marker file does not exist, so it touches nothing.
$parent = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile -Command Start-Sleep -Seconds 600' -WindowStyle Hidden -PassThru
$marker = Join-Path $LogDir 'no-such-marker.flag'
$watchdog = Start-Process -FilePath $exe -ArgumentList "--taskbar-watchdog $($parent.Id) `"$marker`"" -PassThru
Start-Sleep -Seconds 2
Check (-not $watchdog.HasExited) 'kiri.exe is running before the uninstall'
$products = Get-Products
if ($products.Count -ge 1) {
    Check ((Invoke-Msiexec "/x $($products[0])" 'uninstall.log') -eq 0) 'uninstall succeeds'
}
Check ($watchdog.HasExited) 'the uninstall ended the running kiri.exe'
Stop-Process -Id $parent.Id -Force -ErrorAction SilentlyContinue
Check (-not (Test-Path -LiteralPath $installDir)) 'install folder removed'
Check (-not (Test-Path -LiteralPath $shortcut)) 'shortcut removed'
Check ($null -eq (Get-RegValue $kiriKey 'InstallDir')) 'InstallDir removed'
Check ($null -eq (Get-RegValue $runKey 'Kiri')) 'Start with Windows value removed'
Check ((Get-Products).Count -eq 0) 'no Kiri product registered'

if ($failures.Count -gt 0) {
    Write-Host "::error::$($failures.Count) MSI check(s) failed: $($failures -join '; ')"
    exit 1
}
Write-Host 'All MSI checks passed.'
