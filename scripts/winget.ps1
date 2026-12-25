# Prépare les fichiers winget d'une version DÉJÀ PUBLIÉE (l'empreinte vient de la Release).
#   powershell -File scripts/winget.ps1 -Version 2.5.0
# Rien n'est envoyé : la proposition à microsoft/winget-pkgs se fait à la main (docs/MISES-A-JOUR.md).
param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version, [string]$Sortie = "$env:TEMP\winget-periphhub")
$ErrorActionPreference = 'Stop'
$id = 'Sharkytihno.PeriphHub'
$depot = 'https://github.com/Sharkytihno/PeriphHub'
$url = "$depot/releases/download/v$Version/PeriphHub_${Version}_x64-setup.exe"
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$tmp = Join-Path $env:TEMP "periphhub-$Version-setup.exe"
Invoke-WebRequest $url -OutFile $tmp -UseBasicParsing
$sha = (Get-FileHash $tmp -Algorithm SHA256).Hash
Remove-Item $tmp
$dossier = Join-Path $Sortie "manifests\s\Sharkytihno\PeriphHub\$Version"
New-Item -ItemType Directory -Force $dossier | Out-Null
function Save-Manifest($nom, $type, $texte) {
  $corps = "# yaml-language-server: `$schema=https://aka.ms/winget-manifest.$type.1.10.0.schema.json`n" +
    "PackageIdentifier: $id`nPackageVersion: $Version`n$texte`nManifestVersion: 1.10.0`n"
  [IO.File]::WriteAllText((Join-Path $dossier $nom), $corps, (New-Object Text.UTF8Encoding $false))
}
Save-Manifest "$id.yaml" 'version' "DefaultLocale: en-US`nManifestType: version"
Save-Manifest "$id.installer.yaml" 'installer' @"
Platform:
- Windows.Desktop
MinimumOSVersion: 10.0.19041.0
InstallerType: nullsoft
Scope: machine
ElevationRequirement: elevatesSelf
UpgradeBehavior: install
ProductCode: PeriphHub
Installers:
- Architecture: x64
  InstallerUrl: $url
  InstallerSha256: $sha
ManifestType: installer
"@
Save-Manifest "$id.locale.en-US.yaml" 'defaultLocale' @"
PackageLocale: en-US
Publisher: Sharkytihno
PublisherUrl: https://github.com/Sharkytihno
PublisherSupportUrl: $depot/issues
PrivacyUrl: $depot/blob/master/PRIVACY.md
PackageName: PeriphHub
PackageUrl: $depot
License: GPL-3.0-or-later
LicenseUrl: $depot/blob/master/LICENSE
ShortDescription: One light app to adjust mice, keyboards and headsets from many brands.
Description: Adjust DPI, polling rate, lighting and more across brands, stop brand software from running all the time, and optionally view temperatures and control fans.
Tags:
- dpi
- fan-control
- gaming-mouse
- headset
- keyboard
- mouse
- peripherals
- rgb
ReleaseNotesUrl: $depot/releases/tag/v$Version
ManifestType: defaultLocale
"@
Save-Manifest "$id.locale.fr-FR.yaml" 'locale' @"
PackageLocale: fr-FR
ShortDescription: Une seule appli légère pour régler souris, claviers et casques de nombreuses marques.
ManifestType: locale
"@
Write-Host "Fichiers prêts : $dossier"
Write-Host "Vérifier : winget validate --manifest `"$dossier`""
