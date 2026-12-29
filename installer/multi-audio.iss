; Multi-Audio Inno Setup 6 Installer Script
; License: GNU General Public License v3.0 (GPL-3.0)
; Build via: ISCC.exe /DAppVersion=0.1.0 installer\multi-audio.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#define AppName "Multi-Audio"
#define AppPublisher "VelAstra"
#define AppURL "https://github.com/VelAstra/Multi-Audio"
#define AppExeName "Multi-Audio.exe"

[Setup]
AppId={{8F6C8D3E-9C4B-4E91-9A2B-5F0D2A9B1E41}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=Multi-Audio-v{#AppVersion}-win64-setup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
VersionInfoVersion={#AppVersion}
VersionInfoCompany={#AppPublisher}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}
#ifexist "..\assets\multi-audio.ico"
SetupIconFile=..\assets\multi-audio.ico
#endif
#ifexist "..\assets\installer-sidebar.bmp"
WizardImageFile=..\assets\installer-sidebar.bmp
WizardImageStretch=no
#endif
#ifexist "..\assets\installer-header.bmp"
WizardSmallImageFile=..\assets\installer-header.bmp
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Start Multi-Audio when Windows signs in"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "..\dist\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
; Optional launch-at-login task matching Multi-Audio's internal HKCU Run key
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Multi-Audio"; ValueData: """{app}\{#AppExeName}"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart
; Ensure uninstall always removes the HKCU Run entry even if toggled from app settings post-install
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Multi-Audio"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ConfigDir: String;
begin
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent) then
  begin
    ConfigDir := ExpandConstant('{userappdata}\Multi-Audio');
    if DirExists(ConfigDir) then
    begin
      if MsgBox('Do you also want to delete saved settings and device profiles?' + #13#10 + ConfigDir,
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        DelTree(ConfigDir, True, True, True);
      end;
    end;
  end;
end;
