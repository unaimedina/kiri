<#
.SYNOPSIS
Builds Kiri's MSI installer (kiri-<version>-x64.msi) and its .sha256.

.DESCRIPTION
Needs the WiX Toolset v5 CLI and its UI and Util extensions, pinned to the
version CI uses:

    dotnet tool install --global wix --version 5.0.2
    wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2

Build the exe first (cargo build --release in native/). Works in Windows
PowerShell 5.1 and PowerShell 7.

.PARAMETER Version
Version to stamp (x.y.z). Defaults to the VERSION file. A pre-release or build
suffix stays in the file name; the MSI's own version is x.y.z.

.PARAMETER BinDir
Folder with kiri.exe. Defaults to native/target/release.

.PARAMETER OutDir
Output folder. Defaults to native/target/installer.

.PARAMETER Wix
The wix command. Defaults to wix (on PATH).
#>
[CmdletBinding()]
param(
    [string]$Version,
    [string]$BinDir,
    [string]$OutDir,
    [string]$Wix = 'wix'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
if (-not $Version) {
    $Version = (Get-Content -LiteralPath (Join-Path $root 'VERSION') -Raw).Trim()
}
if ($Version -notmatch '^(\d+)\.(\d+)\.(\d+)(?:[-+][0-9A-Za-z.+-]+)?$') {
    throw "Not a SemVer version: '$Version'."
}
$major = [int]$Matches[1]
$minor = [int]$Matches[2]
$patch = [int]$Matches[3]
# Windows Installer versions: major and minor up to 255, build up to 65535.
if ($major -gt 255 -or $minor -gt 255 -or $patch -gt 65535) {
    throw "Version $Version does not fit an MSI ProductVersion."
}
$msiVersion = "$major.$minor.$patch"

if (-not $BinDir) { $BinDir = Join-Path $root 'native\target\release' }
if (-not $OutDir) { $OutDir = Join-Path $root 'native\target\installer' }
$BinDir = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $BinDir 'kiri.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "kiri.exe not found in $BinDir. Run cargo build --release in native/ first."
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$obj = Join-Path $OutDir 'obj'
New-Item -ItemType Directory -Force -Path $obj | Out-Null

# The installed LICENSE joins the licence, the notice of what it doesn't cover, the GPL text and the
# licences of the crates, icons and fonts. The license page leaves out those last ones: they are long.
$license = Join-Path $obj 'LICENSE'
$text = ('LICENSE', 'NOTICE.md', 'LICENSES\GPL-3.0.txt' |
    ForEach-Object { [IO.File]::ReadAllText((Join-Path $root $_)).Trim() }) -join "`n`n----`n`n"
$thirdParty = [IO.File]::ReadAllText((Join-Path $root 'LICENSES\THIRD-PARTY.txt'))
[IO.File]::WriteAllText($license, "$text`n`n----`n`n$thirdParty")
# The license page is RTF; generated so it never drifts.
$rtf = New-Object System.Text.StringBuilder
[void]$rtf.Append('{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fmodern Consolas;}}\f0\fs16 ')
foreach ($ch in $text.ToCharArray()) {
    $code = [int]$ch
    if ($ch -eq "`r") { continue }
    elseif ($ch -eq "`n") { [void]$rtf.Append("\par`r`n") }
    elseif ($ch -eq '\' -or $ch -eq '{' -or $ch -eq '}') { [void]$rtf.Append('\').Append($ch) }
    elseif ($code -gt 126) {
        $signed = if ($code -gt 32767) { $code - 65536 } else { $code }
        [void]$rtf.Append("\u$signed?")
    }
    else { [void]$rtf.Append($ch) }
}
[void]$rtf.Append('}')
$licenseRtf = Join-Path $obj 'license.rtf'
[IO.File]::WriteAllText($licenseRtf, $rtf.ToString(), [Text.Encoding]::ASCII)

$name = "kiri-$Version-x64.msi"
$msi = Join-Path $OutDir $name
$wxs = Join-Path $PSScriptRoot 'kiri.wxs'
$icon = Join-Path $root 'public\kiri.ico'

& $Wix build $wxs `
    -arch x64 `
    -ext WixToolset.UI.wixext `
    -ext WixToolset.Util.wixext `
    -d "Version=$msiVersion" `
    -d "BinDir=$BinDir" `
    -d "LicenseFile=$license" `
    -d "LicenseRtf=$licenseRtf" `
    -d "IconFile=$icon" `
    -intermediatefolder $obj `
    -pdbtype none `
    -o $msi | Out-Host
if ($LASTEXITCODE -ne 0) {
    throw "wix build failed with exit code $LASTEXITCODE."
}

# ICE validation. Expected warnings: ICE61 (same-version upgrades are allowed on
# purpose), ICE69 (the shortcut's target is in another component of the same
# feature) and ICE91 (a per-user package installs into the user's profile).
& $Wix msi validate -sice ICE61 -sice ICE69 -sice ICE91 $msi | Out-Host
if ($LASTEXITCODE -ne 0) {
    throw "MSI validation failed with exit code $LASTEXITCODE."
}

# Same format as sha256sum, which the updater parses.
$hash = (Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$msi.sha256", "$hash  $name`n", [Text.Encoding]::ASCII)

Write-Host "Built $msi (MSI version $msiVersion)"
Write-Output $msi
