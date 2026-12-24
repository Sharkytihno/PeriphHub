# Essai réel, sur un Windows jetable (.github/workflows/essai-installation.yml) : ne pas lancer sur son PC.
#   1. ancienne version installée dans le compte (2.2.1), avec un journal d'allègement et le démarrage auto ;
#   2. mise à jour par le nouvel installeur, comme le fait PeriphHub (/UPDATE) ;
#   3. un seul PeriphHub reste, il s'ouvre, les données et les raccourcis suivent ;
#   4. mémoire et processeur, fenêtre ouverte puis fermée ;
#   5. WebView2 en panne, puis absent : relances, erreur notée, aucun processus oublié ;
#   6. désinstallation propre.
param([Parameter(Mandatory)][string]$Ancien, [Parameter(Mandatory)][string]$Nouveau, [string]$Sortie = 'essai')
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'Réservé aux machines jetables de GitHub Actions' }
New-Item -ItemType Directory -Force $Sortie | Out-Null
$script:echecs = 0
function Test-Point([bool]$Ok, [string]$Quoi) {
  if ($Ok) { Write-Host "OK     $Quoi" } else { Write-Host "ÉCHEC  $Quoi"; $script:echecs++ }
}
function Wait-Until([scriptblock]$Si, [int]$Secondes) {
  $fin = (Get-Date).AddSeconds($Secondes)
  while ((Get-Date) -lt $fin) { if (& $Si) { return $true }; Start-Sleep -Milliseconds 500 }
  return [bool](& $Si)
}
function Get-Tree {
  $tous = Get-CimInstance Win32_Process
  $ids = @($tous | Where-Object Name -eq 'periphhub.exe' | ForEach-Object ProcessId)
  for ($n = 0; $n -lt 5; $n++) { $ids = @($ids + ($tous | Where-Object { $_.ParentProcessId -in $ids } | ForEach-Object ProcessId) | Select-Object -Unique) }
  Get-Process -Id $ids -ErrorAction SilentlyContinue
}
function Measure-App([string]$Nom) {
  $a = Get-Tree; $cpu = ($a | Measure-Object { $_.TotalProcessorTime.TotalMilliseconds } -Sum).Sum
  Start-Sleep 30
  $b = Get-Tree; $cpu2 = ($b | Measure-Object { $_.TotalProcessorTime.TotalMilliseconds } -Sum).Sum
  $mem = ($b | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
  $ws = ($b | Measure-Object WorkingSet64 -Sum).Sum / 1MB
  $ids = @($b | ForEach-Object Id)
  $gt = (Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $_.IDProcess -in $ids } | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
  $ligne = '{0} : {5:N0} Mo dans le Gestionnaire des tâches ({1:N0} Mo réservés, {2:N0} Mo avec le partagé), {3:N1} % d''un cœur, {4} processus' -f $Nom, $mem, $ws, (($cpu2 - $cpu) / 300), @($b).Count, $gt
  Write-Host "MESURE $ligne"; Add-Content "$Sortie/mesures.txt" $ligne -Encoding utf8
}
Add-Type -Namespace Ph -Name Win -MemberDefinition '
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);
  [DllImport("user32.dll")] public static extern bool PrintWindow(System.IntPtr h, System.IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
  public struct RECT { public int L, T, R, B; }'
function Save-Window([IntPtr]$H, [string]$Fichier) {
  Add-Type -AssemblyName System.Drawing
  $r = New-Object Ph.Win+RECT; [void][Ph.Win]::GetWindowRect($H, [ref]$r)
  $bmp = New-Object System.Drawing.Bitmap ([Math]::Max(1, $r.R - $r.L)), ([Math]::Max(1, $r.B - $r.T))
  $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc(); [void][Ph.Win]::PrintWindow($H, $dc, 2); $g.ReleaseHdc($dc)
  $bmp.Save((Join-Path (Resolve-Path $Sortie) $Fichier)); $g.Dispose(); $bmp.Dispose()
}
function Get-Link([string]$P) { if (Test-Path $P) { (New-Object -ComObject WScript.Shell).CreateShortcut($P).TargetPath } }
# La vraie fenêtre, par son titre (PeriphHub garde aussi une petite fenêtre technique)
function Get-Main { $h = [Ph.Win]::FindWindow([NullString]::Value, 'PeriphHub'); if ($h -ne 0 -and [Ph.Win]::IsWindowVisible($h)) { $h } }

$vieux = "$env:LOCALAPPDATA\PeriphHub"; $neuf = "$env:ProgramFiles\PeriphHub"
$cleU = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PeriphHub'
$cleM = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PeriphHub'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$menu = "$([Environment]::GetFolderPath('Programs'))\PeriphHub.lnk"

Write-Host '--- 1. Ancienne version'
Start-Process $Ancien '/S' -Wait
Test-Point (Test-Path "$vieux\periphhub.exe") 'ancienne version dans le compte'
Test-Point ((Get-Link $menu) -eq "$vieux\periphhub.exe") 'son raccourci du menu Démarrer'
Set-Content "$vieux\allegement.json" '[]' -Encoding ascii
if (-not (Test-Path $run)) { New-Item $run -Force | Out-Null }
New-ItemProperty $run PeriphHub -Value "`"$vieux\periphhub.exe`" --background" -Force | Out-Null

Write-Host '--- 2. Mise à jour'
Start-Process $Nouveau '/S /UPDATE' -Wait
Test-Point (Test-Path "$neuf\periphhub.exe") 'nouvelle version dans Program Files'
$v = (Get-Item "$neuf\periphhub.exe").VersionInfo.ProductVersion
Start-Process "$neuf\periphhub.exe"
Test-Point (Wait-Until { $null -ne (Get-Main) } 60) "PeriphHub $v s'ouvre"
Test-Point (Wait-Until { -not (Test-Path "$vieux\periphhub.exe") -and -not (Test-Path $cleU) } 40) 'ancien exemplaire retiré'

Write-Host '--- 3. Un seul PeriphHub'
Test-Point (-not (Test-Path "$vieux\resources") -and -not (Test-Path "$vieux\uninstall.exe")) 'plus aucun fichier du programme'
Test-Point ((Get-Content "$vieux\allegement.json" -Raw).Trim() -eq '[]') "journal de l'allègement gardé"
Test-Point ((Test-Path $cleM)) 'une seule entrée dans les applications installées'
Test-Point ((Get-Link $menu) -eq "$neuf\periphhub.exe") 'le raccourci ouvre le nouveau'
Test-Point ((Get-ItemProperty $run).PeriphHub -like "*$neuf*") 'le démarrage avec Windows aussi'
Test-Point (-not (Test-Path "$vieux\erreurs.log")) 'aucune erreur interne'

Write-Host '--- 4. Légèreté'
Start-Sleep 15
$w = Get-Main
Save-Window $w 'fenetre.png'
Measure-App 'Fenêtre ouverte'
Get-Process periphhub, msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 3
Start-Process "$neuf\periphhub.exe" '--background'
Start-Sleep 40
Test-Point (($null -ne (Get-Process periphhub -ErrorAction SilentlyContinue)) -and ($null -eq (Get-Main))) 'démarre caché en arrière-plan'
Measure-App 'Fenêtre fermée'

# Deux pannes de WebView2 : son programme s'arrête aussitôt, puis il manque tout à fait
$wv = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application"
$lignes = { @(Get-Content "$vieux\erreurs.log" -ErrorAction SilentlyContinue | Where-Object { $_ -match 'ouverture' }).Count }
function Test-Panne([string]$Nom) {
  Remove-Item "$vieux\erreurs.log" -ErrorAction SilentlyContinue
  Start-Process "$neuf\periphhub.exe" '--background'
  Test-Point (Wait-Until { (& $lignes) -ge 4 } 60) "$Nom : 1 essai puis 3 relances, notés"
  Start-Sleep 6
  Test-Point ((& $lignes) -eq 4 -and -not (Get-Process periphhub -ErrorAction SilentlyContinue)) "$Nom : puis arrêt net, sans message bloquant"
  Get-Content "$vieux\erreurs.log" -Encoding utf8 -ErrorAction SilentlyContinue
  Get-Process periphhub -ErrorAction SilentlyContinue | Stop-Process -Force
}
Write-Host '--- 5. WebView2 en panne, puis absent'
Get-Process periphhub, msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 3
$moteur = (Get-ChildItem $wv -Recurse -Filter msedgewebview2.exe | Select-Object -First 1).FullName
takeown /f $moteur | Out-Null; icacls $moteur /grant '*S-1-5-32-544:F' | Out-Null
Rename-Item $moteur 'ecarte.exe'
Set-Content "$env:TEMP\faux.cs" 'class P { static void Main() { } }'
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$moteur" "$env:TEMP\faux.cs"
Test-Panne 'en panne'
Remove-Item $moteur; Rename-Item (Join-Path (Split-Path $moteur) 'ecarte.exe') 'msedgewebview2.exe'
Rename-Item $wv 'Application-ecartee'
Test-Panne 'absent'
Rename-Item "$(Split-Path $wv)\Application-ecartee" 'Application'

Write-Host '--- 6. Désinstallation'
Start-Process "$neuf\uninstall.exe" '/S' -Wait
Test-Point (Wait-Until { -not (Test-Path "$neuf\periphhub.exe") -and -not (Test-Path $cleM) } 60) 'programme retiré'
Test-Point ($null -eq (Get-ItemProperty $run).PeriphHub) 'démarrage avec Windows retiré'

if ($script:echecs) { throw "$($script:echecs) point(s) en échec" }
Write-Host 'Tout est bon.'
