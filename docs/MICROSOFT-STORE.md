# Publication sur le Microsoft Store

Un programme téléchargé sans signature déclenche l'écran « Windows a protégé votre ordinateur ».
Le Microsoft Store signe lui-même les paquets **MSIX** qu'on lui envoie : installé depuis le Store,
PeriphHub n'affiche aucun avertissement. L'inscription est **gratuite** pour un développeur
individuel (depuis septembre 2025).

## Une fois : créer le compte et réserver le nom

1. <https://storedeveloper.microsoft.com> → s'inscrire comme **développeur individuel** (compte
   Microsoft personnel, vérification d'identité).
2. Partner Center → **Applications et jeux** → **Nouveau produit** → **Application MSIX ou PWA** →
   réserver le nom **PeriphHub**.
3. Produit → **Gestion du produit** → **Identité du produit** : noter
   - `Package/Identity/Name` (ex. `12345Sharky.PeriphHub`)
   - `Package/Identity/Publisher` (ex. `CN=1A2B3C4D-…`)
   - `Package/Properties/PublisherDisplayName` (ex. `Sharky`)
4. GitHub → dépôt → Settings → Secrets and variables → Actions → onglet **Variables** :
   `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER`, `MSIX_PUBLISHER_NAME` avec ces trois valeurs
   (ce ne sont pas des secrets).

## Identité réservée (2026-11-02)

| Champ | Valeur |
|---|---|
| Store ID | `9N0SL017556M` — <https://apps.microsoft.com/detail/9N0SL017556M> |
| `Package/Identity/Name` | `Sharkytihno.PeriphHub` |
| `Package/Identity/Publisher` | `CN=3EB06729-0E0E-4944-9842-53A3A0E97D46` |
| `PublisherDisplayName` | `Sharkytihno` |
| Package Family Name | `Sharkytihno.PeriphHub_y0wz1hb3kxsq8` |

Déjà enregistrées dans les variables du dépôt et comme valeurs par défaut de `scripts/build-msix.ps1`.
Le nom doit être soumis au Store dans les 3 mois suivant la réservation.

## À chaque version

La release GitHub (tag `v*`) contient `PeriphHub_<version>_x64.msix`, construit par
`scripts/build-msix.ps1`. Dans le Partner Center : **Soumission** → **Packages** → déposer ce
fichier, puis envoyer en certification (quelques jours la première fois).

## Points à justifier lors de la certification

Historique : la soumission du 11/12/2026 a été refusée (politique 10.6.3) à cause de
`allowElevation`. Depuis, la version Store **ne demande jamais les droits administrateur** :
`allowElevation` est retirée, les opt-out globaux `desktop6` sont remplacés par une seule clé
exclue (virtualisation flexible), et `PawnIO_setup.exe` et `resources/tune` ne sont plus dans le
paquet. Services, tâches planifiées, entrées HKLM, service OpenRGB, capteurs administrateur et
réglages CPU/GPU affichent « version GitHub uniquement ».

Capacités restantes : `runFullTrust` (toujours accordée aux applis de bureau) et
`unvirtualizedResources`. Texte à coller dans le champ de justification (en anglais, pour les
relecteurs) :

```text
runFullTrust: PeriphHub is a Tauri/WebView2 desktop app that talks to USB HID peripherals
(mice, keyboards, headsets).

unvirtualizedResources: this resubmission removes allowElevation entirely and replaces the
previous desktop6 opt-outs with Flexible Virtualization. Answers to each point:

1. Exact registry paths. One key only, strictly HKCU:
   HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved
   (subkeys \Run and \StartupFolder). These are the Task Manager "Startup apps" switches:
   PeriphHub writes the same 12-byte REG_BINARY value Task Manager writes (first byte 03 =
   disabled, 02 = enabled). It never writes, renames or deletes anything under
   HKCU\...\CurrentVersion\Run itself: the original vendor entry is left untouched.
2. Startup folder. No file in any Startup folder is created, moved, renamed or deleted.
   Startup-folder shortcuts are disabled through the StartupApproved\StartupFolder value only,
   so no directory is excluded from virtualization.
3. Manifest section (Flexible Virtualization, no desktop6 opt-out):
   <virtualization:RegistryWriteVirtualization>
     <virtualization:ExcludedKeys>
       <virtualization:ExcludedKey>HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved</virtualization:ExcludedKey>
     </virtualization:ExcludedKeys>
   </virtualization:RegistryWriteVirtualization>
   No FileSystemWriteVirtualization exclusion.
4. Eligible entries. Only startup entries owned by a vendor in PeriphHub's built-in, read-only
   list of peripheral software (src-tauri/src/vendors.rs) can be changed: an entry qualifies only
   if its target path matches that vendor's install folders/executables (Vendor::owns_entry).
   Entries are taken exclusively from that filtered list (slim.rs, active_entries); the UI cannot
   pass an arbitrary entry name. Anti-cheat and security software (Vanguard, BattlEye, FACEIT...)
   are hard-excluded (vendors::protected). Nothing happens until the user picks a vendor and
   confirms the list of changes shown on screen.
5. No HKLM writes, no system-directory changes, no elevation, no unrelated settings. The Store
   build never requests administrator rights (allowElevation removed; the code refuses any UAC
   relaunch when running packaged). Machine-wide entries (HKLM), Windows services and scheduled
   tasks are shown as "GitHub version only" and are not modified by the Store build. This answers
   the reviewer's question: services and scheduled-task management do NOT exist in the Store build.
6. Backup / reversal. Before any change PeriphHub records the vendor, entry kind, scope and name
   in a journal (%LOCALAPPDATA%\PeriphHub\allegement.json, package-private). "Undo" writes the
   "enabled" value back (02) and re-reads Windows to confirm. The user can also re-enable any
   entry in Task Manager > Startup apps, since it is the same Windows mechanism.
7. Uninstall. A packaged app cannot run code at uninstall, so PeriphHub does not restore
   automatically. Nothing is lost: the original vendor entries were never deleted, only their
   Task Manager switch is off. Before uninstalling, "Undo" on each vendor card restores them;
   afterwards, the user re-enables them in Task Manager > Startup apps (standard Windows UI).
   The package-private journal is removed by Windows with the package.

Assurance: this capability is used only for the purpose above and only writes values under the
single key listed in point 1. Full source code (GPL-3.0): https://github.com/Sharkytihno/PeriphHub
```

## Construire le paquet à la main

```powershell
npx tauri build --no-bundle
./scripts/fetch-headsetcontrol.ps1
./scripts/fetch-openrgb.ps1
./scripts/build-msix.ps1 -IdentityName "..." -Publisher "CN=..." -PublisherName "..."
```
