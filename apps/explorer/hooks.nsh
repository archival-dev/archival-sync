!macro NSIS_HOOK_POSTINSTALL
  ExecWait 'regsvr32.exe /s "$INSTDIR\archival_sync_explorer.dll"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait 'regsvr32.exe /s /u "$INSTDIR\archival_sync_explorer.dll"'
!macroend
