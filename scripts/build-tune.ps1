# Compile les binaires compagnons natifs Rust du module Optimisation :
#   - PeriphHubTune.exe  (backends ADLX/NVML/IGCL, PawnIO SMU/MSR, Watchdog v2.1+, service Windows)
#   - PeriphHubBench.exe (moteur de stress & benchmark DX12 multi-in-flight / CPU / RAM sans pagination)
# Produit : src-tauri/resources/tune/ (hors git, empreintes SHA-256 figées par src-tauri/build.rs).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$dest = Join-Path $root 'src-tauri\resources\tune'
New-Item -ItemType Directory -Force $dest | Out-Null

$helperManifest = Join-Path $root 'src-tauri\crates\tune-helper\Cargo.toml'
$benchManifest  = Join-Path $root 'src-tauri\crates\tune-bench\Cargo.toml'

# Efface les chemins locaux du profil utilisateur dans les chaînes de diagnostic des binaires (I18)
$remapFlags = "--remap-path-prefix=$root=/src"
if ($env:USERPROFILE) { $remapFlags += " --remap-path-prefix=$($env:USERPROFILE)=/user" }
$prevRustFlags = $env:RUSTFLAGS
$env:RUSTFLAGS = if ($prevRustFlags) { "$prevRustFlags $remapFlags" } else { $remapFlags }

try {
  Write-Host 'Compilation PeriphHubTune.exe (release)...'
  cargo build --release --locked --manifest-path $helperManifest
  if ($LASTEXITCODE -ne 0) { throw "Échec compilation tune-helper (code $LASTEXITCODE)" }

  Write-Host 'Compilation PeriphHubBench.exe (release)...'
  cargo build --release --locked --manifest-path $benchManifest
  if ($LASTEXITCODE -ne 0) { throw "Échec compilation tune-bench (code $LASTEXITCODE)" }
} finally {
  $env:RUSTFLAGS = $prevRustFlags
}

$helperBin = Join-Path $root 'src-tauri\crates\tune-helper\target\release\PeriphHubTune.exe'
$benchBin  = Join-Path $root 'src-tauri\crates\tune-bench\target\release\PeriphHubBench.exe'

Copy-Item $helperBin (Join-Path $dest 'PeriphHubTune.exe') -Force
Copy-Item $benchBin  (Join-Path $dest 'PeriphHubBench.exe') -Force

Get-FileHash (Join-Path $dest 'PeriphHubTune.exe'), (Join-Path $dest 'PeriphHubBench.exe') -Algorithm SHA256 | Format-Table -AutoSize
Write-Host "Binaires copiés dans $dest"
