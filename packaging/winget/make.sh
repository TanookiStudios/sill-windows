#!/bin/bash
# Writes the three winget manifests for a released version, with the real installer checksums.
# Usage: packaging/winget/make.sh v0.2.0   (the release must already be on GitHub, and not a test version)
set -euo pipefail
tag=$1; ver=${tag#v}
here=$(cd "$(dirname "$0")" && pwd); out=$here/manifests/t/TanookiStudios/SillForWindows/$ver
base=https://github.com/TanookiStudios/sill-windows/releases/download/$tag
mkdir -p "$out"
sha() { curl -fsSL "$base/$1" | shasum -a 256 | cut -d' ' -f1 | tr a-f A-F; }
x64=$(sha SillSetup.exe); arm=$(sha SillSetup-arm64.exe)
id=TanookiStudios.SillForWindows
cat > "$out/$id.yaml" <<Y
PackageIdentifier: $id
PackageVersion: $ver
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
Y
cat > "$out/$id.installer.yaml" <<Y
PackageIdentifier: $id
PackageVersion: $ver
InstallerType: inno
Scope: user
InstallModes: [interactive, silent, silentWithProgress]
InstallerSwitches:
  Custom: /CURRENTUSER # without it, setup stops to ask who it is for, even when silent
UpgradeBehavior: install
Installers:
- Architecture: x64
  InstallerUrl: $base/SillSetup.exe
  InstallerSha256: $x64
- Architecture: arm64
  InstallerUrl: $base/SillSetup-arm64.exe
  InstallerSha256: $arm
ManifestType: installer
ManifestVersion: 1.6.0
Y
cat > "$out/$id.locale.en-US.yaml" <<Y
PackageIdentifier: $id
PackageVersion: $ver
PackageLocale: en-US
Publisher: Tanooki Studios
PublisherUrl: https://tanookistudios.com
PackageName: Sill for Windows
PackageUrl: https://sillforwindows.tanookistudios.com
License: Apache-2.0
LicenseUrl: https://github.com/TanookiStudios/sill-windows/blob/main/LICENSE
ShortDescription: Lets the Sill app on an iPad or iPhone show and control this PC.
Description: An unofficial Windows host for the Sill app. Your iPad or iPhone sees and controls the PC directly over your Wi-Fi, encrypted, with no account and no server.
Tags: [remote-desktop, ipad, screen-sharing]
ReleaseNotesUrl: https://github.com/TanookiStudios/sill-windows/releases/tag/$tag
ManifestType: defaultLocale
ManifestVersion: 1.6.0
Y
echo "wrote $out"; ls "$out"
