!macro NSIS_HOOK_POSTINSTALL
  ; Generate com.macfetch.native.json with properly escaped Windows path
  ExecWait '"$INSTDIR\winfetch-native-host.exe" --write-manifest "$INSTDIR"'

  ; Register Chrome Native Messaging host for the current user
  WriteRegStr HKCU "Software\Google\Chrome\NativeMessagingHosts\com.macfetch.native" "" "$INSTDIR\com.macfetch.native.json"

  ; Register macfetch:// custom URL protocol handler
  WriteRegStr HKCU "Software\Classes\macfetch" "" "URL:WinFetch Protocol"
  WriteRegStr HKCU "Software\Classes\macfetch" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\macfetch\shell\open\command" "" '"$INSTDIR\WinFetch.exe" "%1"'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\com.macfetch.native.json"
  DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\com.macfetch.native"
  DeleteRegKey HKCU "Software\Classes\macfetch"
!macroend
