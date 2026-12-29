; Installer für Inno Setup 6. Gebaut wird er mit release.ps1, das Version, Programm und Beilagen angibt.

#define Projekt "https://github.com/Danizzel/Glimmertone"

[Setup]
; Bleibt für immer gleich, daran erkennt Windows die ältere Version.
AppId={{0E138150-D337-4522-A91F-6D5C55B83CCC}
AppName=Glimmertone
AppVersion={#Version}
AppVerName=Glimmertone {#Version}
AppPublisher=Danizzel
AppPublisherURL={#Projekt}
AppSupportURL={#Projekt}/issues
VersionInfoVersion={#Version}
; Nur für diesen Benutzer, darum ohne Adminrechte.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Glimmertone
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputBaseFilename=Glimmertone-Setup
SetupIconFile=..\crates\gt-app\glimmertone.ico
UninstallDisplayIcon={app}\glimmertone.exe
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
; Läuft das Programm noch, schließt es der Installer und öffnet es am Ende selbst wieder.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktop"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Programm}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "Lizenz.txt"; Flags: ignoreversion
Source: "{#Beilagen}\Lizenzen.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Beilagen}\Lizenzen-Rust.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Glimmertone"; Filename: "{app}\glimmertone.exe"; Comment: "Musik sichtbar machen"
Name: "{autodesktop}\Glimmertone"; Filename: "{app}\glimmertone.exe"; Tasks: desktop

[Run]
Filename: "{app}\glimmertone.exe"; Description: "{cm:LaunchProgram,Glimmertone}"; Flags: nowait postinstall skipifsilent
; Nach einem Update aus dem Programm heraus geht es ohne Frage weiter.
Filename: "{app}\glimmertone.exe"; Flags: nowait; Check: IstUpdate

[Code]
function IstUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and CheckForMutexes('Glimmertone.Laeuft') do
    Result := SuppressibleMsgBox('Glimmertone läuft noch. Bitte beende es und klick dann auf „OK“.',
      mbError, MB_OKCANCEL, IDCANCEL) = IDOK;
end;
