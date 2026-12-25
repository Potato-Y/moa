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

[Files]
Source: "..\dist\moa-{#Version}-x64\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\moa"; Filename: "{app}\moa.exe"; WorkingDir: "{%USERPROFILE}"

[Run]
Filename: "{app}\moa.exe"; Description: "{cm:LaunchProgram,moa}"; WorkingDir: "{%USERPROFILE}"; Flags: nowait postinstall skipifsilent
