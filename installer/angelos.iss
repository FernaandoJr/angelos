[Setup]
AppId=Angelos
AppName=Angelos
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Angelos
DefaultGroupName=Angelos
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=Angelos-{#AppVersion}-Setup
WizardStyle=modern
SetupIconFile=..\assets\angelos.ico
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\angelos.exe
CloseApplications=yes

[Files]
Source: "{#AppBinary}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Angelos"; Filename: "{app}\angelos.exe"

[Messages]
FinishedLabel=Angelos was installed. Install the Codex CLI and make sure codex.exe is on PATH before connecting a profile.
