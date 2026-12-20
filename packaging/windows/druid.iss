; Установщик Druid для Windows (Inno Setup 6).
; Ставится в профиль пользователя без прав администратора — так встроенное
; обновление может заменить druid.exe само.
;   iscc /DVersion=0.2.0 /DSource=..\..\target\release\druid.exe /DOutDir=..\..\dist packaging\windows\druid.iss

#ifndef Version
  #define Version "0.1.0"
#endif
#ifndef Source
  #define Source "..\..\target\release\druid.exe"
#endif
#ifndef XraySource
  ; Папка с xray.exe и xray-LICENSE: python packaging\xray\fetch.py windows-x86_64 target\xray
  #define XraySource "..\..\target\xray"
#endif
#ifndef OutDir
  #define OutDir "..\..\dist"
#endif

[Setup]
AppId={{6F1D0C47-8B1E-4C4B-9C59-0D5D2C1B7A11}
AppName=Druid
AppVersion={#Version}
AppVerName=Druid {#Version}
AppPublisher=Druid
DefaultDirName={localappdata}\Programs\Druid
DefaultGroupName=Druid
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=Druid-{#Version}-windows-x64-setup
SetupIconFile=..\icons\druid.ico
UninstallDisplayIcon={app}\druid.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Source}"; DestDir: "{app}"; DestName: "druid.exe"; Flags: ignoreversion
Source: "{#XraySource}\xray.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#XraySource}\xray-LICENSE"; DestDir: "{app}"; DestName: "xray-LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Druid"; Filename: "{app}\druid.exe"
Name: "{userdesktop}\Druid"; Filename: "{app}\druid.exe"; Tasks: desktopicon

[Registry]
; Druid в списке браузеров Windows («Приложения по умолчанию»).
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid"; ValueType: string; ValueData: "Druid"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid\DefaultIcon"; ValueType: string; ValueData: "{app}\druid.exe,0"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid\shell\open\command"; ValueType: string; ValueData: """{app}\druid.exe"""
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Druid"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Лёгкий браузер на Rust"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "DruidURL"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Druid\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "DruidURL"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Druid"; ValueData: "Software\Clients\StartMenuInternet\Druid\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\DruidURL"; ValueType: string; ValueData: "Druid URL"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\DruidURL\DefaultIcon"; ValueType: string; ValueData: "{app}\druid.exe,0"
Root: HKCU; Subkey: "Software\Classes\DruidURL\shell\open\command"; ValueType: string; ValueData: """{app}\druid.exe"" ""%1"""

[Run]
Filename: "{app}\druid.exe"; Description: "{cm:LaunchProgram,Druid}"; Flags: nowait postinstall skipifsilent
