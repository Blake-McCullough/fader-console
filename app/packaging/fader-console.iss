; Windows installer for the PC app (Rust + Tauri build). Built by app.yml:
;   iscc /DAppVersion=0.3.0 /DSourceDir=..\src-tauri\target\release packaging\fader-console.iss
;
; Same identity as the Python app's installer (pc/packaging/fader-console.iss): same AppId,
; folder, exe name, output name, Start-up task and Run value, so this installer upgrades a
; Python install in place and the Python app's self-updater can run it.
;
; The app's windows need the Microsoft Edge WebView2 Runtime (part of Windows 11, and of
; Windows 10 with a current Edge). If it's missing, Microsoft's small Evergreen bootstrapper,
; packed into this installer, installs it before anything else changes (it downloads the
; runtime itself). If that fails, setup stops and the old version stays as it was.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\src-tauri\target\release"
#endif
#ifndef WebView2Setup
  #define WebView2Setup "MicrosoftEdgeWebview2Setup.exe"
#endif
#ifndef OutputDir
  #define OutputDir ".."
#endif

[Setup]
AppId={{29271FB9-5E0E-4A3A-8310-8CBE0DF8F3B9}
AppName=Fader Console
AppVersion={#AppVersion}
AppPublisher=Blake McCullough
AppPublisherURL=https://github.com/Blake-McCullough/fader-console
DefaultDirName={localappdata}\Programs\Fader Console
DefaultGroupName=Fader Console
DisableProgramGroupPage=yes
; Installs for the current user only: no admin prompt, and updates can
; replace the files without asking either.
PrivilegesRequired=lowest
OutputBaseFilename=FaderConsole-Setup-x64
OutputDir={#OutputDir}
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
SetupIconFile=..\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\FaderConsole.exe
CloseApplications=force
RestartApplications=no

[Tasks]
Name: "startup"; Description: "Start Fader Console when I log in"; GroupDescription: "Start-up:"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
; The whole app is one exe (the window's files are inside it).
Source: "{#SourceDir}\FaderConsole.exe"; DestDir: "{app}"; Flags: ignoreversion
; Only unpacked when the WebView2 Runtime is missing (see [Code]).
Source: "{#WebView2Setup}"; Flags: dontcopy

[InstallDelete]
; Left-over files from older versions (the Python app's PyInstaller files).
Type: filesandordirs; Name: "{app}\_internal"

[Registry]
; Same entry the app's "Start Fader Console when I log in" option uses.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FaderConsole"; ValueData: """{app}\FaderConsole.exe"" --background"; Flags: uninsdeletevalue; Tasks: startup

[Icons]
Name: "{autoprograms}\Fader Console"; Filename: "{app}\FaderConsole.exe"
Name: "{autodesktop}\Fader Console"; Filename: "{app}\FaderConsole.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\FaderConsole.exe"; Description: "Start Fader Console"; Flags: nowait postinstall skipifsilent
; After an update from inside the app (a silent install), start it again in the tray.
Filename: "{app}\FaderConsole.exe"; Parameters: "--background"; Flags: nowait skipifnotsilent

[UninstallRun]
Filename: "{app}\FaderConsole.exe"; Parameters: "--quit"; Flags: runhidden skipifdoesntexist; RunOnceId: "QuitFaderConsole"

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
const
  // The WebView2 Runtime's EdgeUpdate client id; "pv" is the installed version.
  WebView2Key = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WebView2Page = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703';

function WebView2Found(Root: Integer): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Root, WebView2Key, 'pv', Version)
    and (Version <> '') and (Version <> '0.0.0.0');
end;

// Installed for the whole machine (the 32-bit registry view, as Microsoft documents it, or the
// 64-bit one) or for this user.
function HasWebView2(): Boolean;
begin
  Result := WebView2Found(HKLM32) or WebView2Found(HKLM64) or WebView2Found(HKCU);
end;

// Before any file changes: install the WebView2 Runtime if it's missing, or stop.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if HasWebView2() then
    Exit;
  Log('The WebView2 Runtime is missing: running its bootstrapper');
  ExtractTemporaryFile('{#WebView2Setup}');
  if not Exec(ExpandConstant('{tmp}\{#WebView2Setup}'), '/silent /install', '',
              SW_HIDE, ewWaitUntilTerminated, Code) then
    Code := -1;
  Log(Format('WebView2 bootstrapper exit code: %d', [Code]));
  if not HasWebView2() then
    Result := 'Fader Console needs the Microsoft Edge WebView2 Runtime, and it couldn''t be ' +
      'installed (error ' + IntToStr(Code) + '). Check the internet connection and run this ' +
      'setup again, or install the runtime from ' + WebView2Page + ' first.';
end;
