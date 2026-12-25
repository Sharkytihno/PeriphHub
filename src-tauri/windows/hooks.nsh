; Hooks de l'installeur NSIS (bundle.windows.nsis.installerHooks dans tauri.conf.json).
;
; Mise à jour intégrée : PeriphHub lance l'installeur (/P /UPDATE /R) puis se ferme aussitôt.
; L'installeur de Tauri demande ensuite au Restart Manager de fermer tout processus qui utilise
; periphhub.exe ; si l'ancien PeriphHub est encore en train de se fermer (WebView2, appareil USB
; qui ne rend pas la main…), Windows refuse de le terminer et l'installeur abandonnait avec
; « La fermeture de PeriphHub a échoué. Veuillez fermer l'application et réessayer. »
;
; Ici, AVANT cette vérification et seulement en mise à jour :
;   1. on attend jusqu'à 15 s que periphhub.exe soit libéré (le cas normal : quelques dixièmes de s) ;
;   2. s'il est toujours verrouillé, on le RENOMME (Windows l'autorise pour un programme en cours) :
;      le nouveau s'installe à côté, l'ancien processus finit de se fermer tout seul, et PeriphHub
;      supprime les fichiers « .old » à son prochain lancement.
; Ce hook est dans l'installeur de la NOUVELLE version : il protège aussi les mises à jour lancées
; depuis une ancienne version.

!macro PH_FREE_FILE path
  ClearErrors
  FileOpen $1 "${path}" a
  ${IfNot} ${Errors}
    FileClose $1
  ${Else}
    ; verrouillé : on l'écarte sous un autre nom (un .old d'une mise à jour précédente peut
    ; lui-même être encore verrouillé, d'où les noms de secours)
    Delete "${path}.old"
    ClearErrors
    Rename "${path}" "${path}.old"
    ${If} ${Errors}
      Delete "${path}.old2"
      ClearErrors
      Rename "${path}" "${path}.old2"
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${If} $UpdateMode = 1
    Push $0
    Push $1
    StrCpy $0 0
    ph_wait:
      IfFileExists "$INSTDIR\${MAINBINARYNAME}.exe" 0 ph_done
      ClearErrors
      FileOpen $1 "$INSTDIR\${MAINBINARYNAME}.exe" a
      IfErrors ph_locked
      FileClose $1
      Goto ph_done
    ph_locked:
      IntOp $0 $0 + 1
      IntCmp $0 30 ph_force 0 ph_force
      Sleep 500
      Goto ph_wait
    ph_force:
      !insertmacro PH_FREE_FILE "$INSTDIR\${MAINBINARYNAME}.exe"
    ph_done:
    ; HeadsetControl (lancé par PeriphHub pour les casques) : même traitement, sans attente
    ${If} ${FileExists} "$INSTDIR\resources\headsetcontrol.exe"
      !insertmacro PH_FREE_FILE "$INSTDIR\resources\headsetcontrol.exe"
    ${EndIf}
    Pop $1
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Éclairage de la mémoire activé (service OpenRGB de PeriphHub, src-tauri/src/openrgb_service.rs) :
  ; PeriphHub le retire lui-même, avec une validation Windows, tant que son exe est encore là.
  ; Jamais en mise à jour : le service continue avec la nouvelle version.
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PROGRAMFILES64\PeriphHub-OpenRGB\OpenRGB.exe"
    ExecShellWait "runas" "$INSTDIR\${MAINBINARYNAME}.exe" "--openrgb-service uninstall" SW_HIDE
  ${EndIf}
  ; Températures activées (service des capteurs, src-tauri/src/sensors.rs) : même traitement
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PROGRAMFILES64\PeriphHub-Sensors\PeriphHubSensors.exe"
    ExecShellWait "runas" "$INSTDIR\${MAINBINARYNAME}.exe" "--sensors-service uninstall" SW_HIDE
  ${EndIf}
  ; Optimisation & Watchdog : remet d'abord un éventuel GPU AMD géré aux valeurs d'usine en session utilisateur (N6),
  ; puis vérifie la présence réelle du service PeriphHubTuneSvc (sc.exe query) ou du dossier installé,
  ; exécute la désinstallation privilégiée et BLOQUE la désinstallation (MessageBox + Abort) si le service survit.
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$INSTDIR\resources\tune\PeriphHubTune.exe"
    ExecWait '"$INSTDIR\resources\tune\PeriphHubTune.exe" --rollback-user' $0
    ${If} $0 <> 0
      DetailPrint "Avertissement : remise usine GPU/session utilisateur incomplète (code $0)."
      MessageBox MB_ICONEXCLAMATION|MB_OK "Avertissement : la remise usine GPU/session utilisateur est incomplète (code $0). Vérifiez vos réglages GPU dans Adrenalin ou relancez le retour usine."
    ${EndIf}
  ${EndIf}
  ${If} $UpdateMode <> 1
    ExpandEnvStrings $2 "%ProgramData%"
    nsExec::ExecToStack '"$SYSDIR\sc.exe" query PeriphHubTuneSvc'
    Pop $0
    Pop $1
    ${If} $0 <> 1060
    ${OrIf} ${FileExists} "$PROGRAMFILES64\PeriphHub-Tune\PeriphHubTune.exe"
    ${OrIf} ${FileExists} "$2\PeriphHub\Tune\state.json"
    ${OrIf} ${FileExists} "$2\PeriphHub\Tune\backup-machine.json"
      ExecShellWait "runas" "$INSTDIR\${MAINBINARYNAME}.exe" "--tune-service uninstall" SW_HIDE
      nsExec::ExecToStack '"$SYSDIR\sc.exe" query PeriphHubTuneSvc'
      Pop $0
      Pop $1
      ${If} $0 <> 1060
        MessageBox MB_ICONSTOP|MB_OK "Désinstallation interrompue : le service système PeriphHubTuneSvc n'a pas pu être supprimé (code sc=$0). Réessayez en acceptant la demande de Windows, ou cliquez sur « Retirer » dans PeriphHub > Optimisation > Aller plus loin.$\r$\n$\r$\nUninstall stopped: a PeriphHub service could not be removed. Try again and accept the Windows prompt."
        Abort
      ${EndIf}
      ${If} ${FileExists} "$2\PeriphHub\Tune\state.json"
      ${OrIf} ${FileExists} "$2\PeriphHub\Tune\backup-machine.json"
        MessageBox MB_ICONSTOP|MB_OK "Désinstallation interrompue : une partie des réglages n'a pas pu être annulée. Redémarrez le PC, cliquez sur « Tout annuler » dans PeriphHub > Optimisation, puis réessayez.$\r$\n$\r$\nUninstall stopped: some settings could not be undone. Restart the PC, click Undo everything in PeriphHub > Optimization, then try again."
        Abort
      ${EndIf}
      ${If} ${FileExists} "$PROGRAMFILES64\PeriphHub-Tune\PeriphHubTune.exe"
        MessageBox MB_ICONEXCLAMATION|MB_OK "Avertissement : le service PeriphHubTuneSvc est supprimé mais le dossier $PROGRAMFILES64\PeriphHub-Tune n'a pas encore pu être effacé (un fichier est peut-être en cours de libération)."
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; « Démarrer avec Windows » (option de PeriphHub) : rien ne doit survivre à la désinstallation,
  ; sauf en mise à jour (l'installeur désinstalle l'ancienne version avant d'installer la nouvelle)
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PeriphHub"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "PeriphHub"
    ; Journal des erreurs internes : inutile sans PeriphHub. Le journal d'allègement (allegement.json)
    ; reste, pour pouvoir annuler l'allègement après une réinstallation ; dossier retiré s'il est vide.
    Delete "$LOCALAPPDATA\PeriphHub\erreurs.log"
    RMDir "$LOCALAPPDATA\PeriphHub"
  ${EndIf}
  Delete "$INSTDIR\${MAINBINARYNAME}.exe.old"
  Delete "$INSTDIR\${MAINBINARYNAME}.exe.old2"
  Delete "$INSTDIR\resources\headsetcontrol.exe.old"
  Delete "$INSTDIR\resources\headsetcontrol.exe.old2"
!macroend
