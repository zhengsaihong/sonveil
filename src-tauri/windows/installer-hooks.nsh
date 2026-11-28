!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\sonveil.startup-error.log"
  RMDir "$INSTDIR"
!macroend
