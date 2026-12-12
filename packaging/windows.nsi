Unicode true
RequestExecutionLevel user
Name "Lumen"
BrandingText "Lumen  ${VERSION}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Lumen"
ManifestDPIAware true
SetCompressor /FINAL zlib
CRCCheck force
AllowSkipFiles off
ShowInstDetails nevershow
ShowUninstDetails nevershow

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "${LIST}"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\jp.lumenstudio.desktop"
!define WEBVIEW "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define MUI_ICON "${APPICON}"
!define MUI_UNICON "${APPICON}"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Lumen ${VERSION} をインストール"
!define MUI_WELCOMEPAGE_TEXT "RAW 現像とカラー編集をこの PC で利用できます。AI モデルとサンプル写真を含みます。$\r$\n$\r$\n現在のユーザーのみにインストールし、スタートメニューに Lumen を追加します。更新する場合は、先に Lumen を終了してください。$\r$\n$\r$\n保存先$\r$\n$INSTDIR$\r$\n$\r$\n必要な空き容量　約 1.5 GB"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\Lumen.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Lumen を起動する"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Lumen 本体、同梱の AI モデルとサンプルを削除します。個人の写真、編集履歴、接続設定は残ります。先に Lumen を終了してください。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "Japanese"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1041 "ProductName" "Lumen"
VIAddVersionKey /LANG=1041 "FileDescription" "Lumen セットアップ"
VIAddVersionKey /LANG=1041 "CompanyName" "Lumen Studio"
VIAddVersionKey /LANG=1041 "LegalCopyright" "Lumen contributors"
VIAddVersionKey /LANG=1041 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1041 "ProductVersion" "${VERSION}"

; Never follow a junction/symlink inside the install tree. No user paths are read
; from a previous install and no recursive deletion is used, even on uninstall.
!macro RequirePlainPath path
  System::Call 'kernel32::GetFileAttributesW(w "${path}") i.r1'
  ${If} $1 != -1
    IntOp $1 $1 & 0x400
    ${If} $1 != 0
      MessageBox MB_ICONSTOP|MB_OK "リンク先への書き込みを防ぐため処理を中止しました。$\r$\n${path}" /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
!macroend

Function .onInit
  SetShellVarContext current
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Lumen"
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "64 ビット版の Windows が必要です。" /SD IDOK
    Abort
  ${EndIf}
  ; Microsoft's Evergreen Runtime detection uses the 32-bit EdgeUpdate view.
  SetRegView 32
  ReadRegStr $0 HKLM "${WEBVIEW}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "${WEBVIEW}" "pv"
    ${If} $0 == ""
    ${OrIf} $0 == "0.0.0.0"
      MessageBox MB_YESNO|MB_ICONQUESTION "専用ウィンドウには Microsoft Edge WebView2 ランタイムが必要です。Microsoft のダウンロードページを開きますか？$\r$\n$\r$\n後で導入する場合は、ブラウザー版も利用できます。" /SD IDNO IDNO skipWebView
      ExecShell "open" "https://developer.microsoft.com/ja-jp/microsoft-edge/webview2/"
      skipWebView:
    ${EndIf}
  ${EndIf}
  SetRegView 64
  ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
  ${If} $0 != "$INSTDIR"
    IfFileExists "$INSTDIR\*.*" occupied
    IfFileExists "$SMPROGRAMS\Lumen Studio\Lumen.lnk" occupied
    IfFileExists "$SMPROGRAMS\Lumen Studio\Lumen (ブラウザー).lnk" occupied
  ${EndIf}
  Return
  occupied:
    MessageBox MB_ICONSTOP|MB_OK "既存のファイルを保護するためインストールを中止しました。保存先とスタートメニューの Lumen Studio フォルダーを確認してください。" /SD IDOK
    Abort
FunctionEnd

!macro CheckTarget
  !insertmacro RequirePlainPath "$LOCALAPPDATA\Programs"
  !insertmacro RequirePlainPath "$INSTDIR"
  !insertmacro RequirePlainPath "$INSTDIR\Uninstall.exe"
  !insertmacro RequirePlainPath "$SMPROGRAMS\Lumen Studio"
  !insertmacro RequirePlainPath "$SMPROGRAMS\Lumen Studio\Lumen.lnk"
  !insertmacro RequirePlainPath "$SMPROGRAMS\Lumen Studio\Lumen (ブラウザー).lnk"
  !insertmacro CheckFiles
!macroend

Section "Lumen"
  !insertmacro CheckTarget
  ; Reserve ownership before writing the large models. A cancelled extraction
  ; can then be retried without treating our own partial install as foreign.
  ClearErrors
  WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
  IfErrors 0 reserved
    MessageBox MB_ICONSTOP|MB_OK "インストール先を登録できませんでした。" /SD IDOK
    Abort
  reserved:
  !insertmacro InstallFiles
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\Lumen Studio"
  CreateShortcut "$SMPROGRAMS\Lumen Studio\Lumen.lnk" "$INSTDIR\Lumen.exe"
  CreateShortcut "$SMPROGRAMS\Lumen Studio\Lumen (ブラウザー).lnk" "$INSTDIR\Lumen.exe" "--browser"
  WriteRegStr HKCU "${ARP}" "DisplayName" "Lumen"
  WriteRegStr HKCU "${ARP}" "Publisher" "Lumen Studio"
  WriteRegStr HKCU "${ARP}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\Lumen.exe,0"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${ARP}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${ARP}" "NoModify" 1
  WriteRegDWORD HKCU "${ARP}" "NoRepair" 1
  WriteRegDWORD HKCU "${ARP}" "EstimatedSize" ${SIZE_KB}
SectionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
  ${If} $INSTDIR != "$LOCALAPPDATA\Programs\Lumen"
  ${OrIf} $0 != "$INSTDIR"
    MessageBox MB_OK|MB_ICONSTOP "Lumen のインストール先を確認できません。削除を中止しました。" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro CheckTarget
  ClearErrors
  Delete "$INSTDIR\Lumen.exe"
  IfErrors 0 continueUninstall
    MessageBox MB_OK|MB_ICONSTOP "Lumen を終了してから、もう一度お試しください。" /SD IDOK
    Abort
  continueUninstall:
  !insertmacro RemoveFiles
  Delete "$SMPROGRAMS\Lumen Studio\Lumen.lnk"
  Delete "$SMPROGRAMS\Lumen Studio\Lumen (ブラウザー).lnk"
  RMDir "$SMPROGRAMS\Lumen Studio"
  DeleteRegKey HKCU "${ARP}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
