; DKM NSIS hooks. The uninstaller asks dkm.exe to remove what it added
; outside the install folder (browser native-host registration, autostart)
; and, when "Delete the application data" is ticked, the user's data folder
; and saved credentials. Updates do not run this (see the template's
; $UpdateMode), so settings, history and download checkpoints survive.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ${If} $DeleteAppDataCheckboxState = 1
      nsExec::Exec '"$INSTDIR\dkm.exe" --uninstall --purge'
    ${Else}
      nsExec::Exec '"$INSTDIR\dkm.exe" --uninstall'
    ${EndIf}
    Pop $0
  ${EndIf}
!macroend
