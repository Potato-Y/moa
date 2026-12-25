; Makes dist\moa-<version>-x64-setup.exe from the folder that package.ps1 filled.
#ifndef Version
  #error Run scripts\package.ps1
#endif

[Setup]
; Windows and winget know moa by this id, so it never changes.
AppId={{7223FC40-A240-499C-BEFB-347B8B790A1C}
AppName=moa
AppVersion={#Version}
AppVerName=moa
AppPublisher=Potato-Y
AppPublisherURL=https://github.com/Potato-Y/moa
AppSupportURL=https://github.com/Potato-Y/moa/issues
AppUpdatesURL=https://github.com/Potato-Y/moa/releases
AppCopyright=Copyright (c) 2026 Potato-Y
VersionInfoVersion={#Version}
DefaultDirName={autopf}\moa
; For the current user, without administrator rights.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; Closing moa ends the programs in it. So people close it, and setup stops until they did.
AppMutex=moa-is-running
CloseApplications=no
DisableProgramGroupPage=yes
DisableWelcomePage=yes
WizardStyle=modern dynamic
SetupIconFile=..\assets\moa.ico
UninstallDisplayIcon={app}\moa.exe
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename=moa-{#Version}-x64-setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"

[CustomMessages]
english.OpenInMoa=Open in moa
korean.OpenInMoa=moa로 열기
english.AddToFolderMenu=Add "%1" to the right-click menu of folders in File Explorer
korean.AddToFolderMenu=파일 탐색기에서 폴더의 빈 곳을 우클릭하면 나오는 메뉴에 '%1' 추가

[Tasks]
Name: "foldermenu"; Description: "{cm:AddToFolderMenu,{cm:OpenInMoa}}"

[Files]
Source: "..\dist\moa-{#Version}-x64\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\moa"; Filename: "{app}\moa.exe"; WorkingDir: "{%USERPROFILE}"

[Registry]
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\moa"; ValueType: string; ValueData: "{cm:OpenInMoa}"; Flags: uninsdeletekey; Tasks: foldermenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\moa"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\moa.exe"; Tasks: foldermenu
; Without this, moa runs inside the folder, and nobody can rename or delete the folder until moa ends.
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\moa"; ValueType: string; ValueName: "NoWorkingDirectory"; Tasks: foldermenu
; %V is C:\ for a drive. The \. keeps its backslash from escaping the quote.
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\moa\command"; ValueType: string; ValueData: """{app}\moa.exe"" --dir ""%V\."""; Tasks: foldermenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\moa"; Flags: deletekey; Tasks: not foldermenu

[Run]
Filename: "{app}\moa.exe"; Description: "{cm:LaunchProgram,moa}"; WorkingDir: "{%USERPROFILE}"; Flags: nowait postinstall skipifsilent
