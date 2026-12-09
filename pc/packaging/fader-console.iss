; Windows installer for the PC app. Built by the release workflow:
;   iscc /DAppVersion=0.1.0 /DSourceDir=..\dist\FaderConsole packaging\fader-console.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\FaderConsole"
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
OutputDir=..
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
SetupIconFile=..\data\fader-console.ico
UninstallDisplayIcon={app}\FaderConsole.exe
CloseApplications=force
RestartApplications=no

[Tasks]
Name: "startup"; Description: "Start Fader Console when I log in"; GroupDescription: "Start-up:"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
; Left-over files from older versions.
Type: filesandordirs; Name: "{app}\_internal"

[Registry]
; Same entry the app's "Start when I log in" tray option uses.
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
