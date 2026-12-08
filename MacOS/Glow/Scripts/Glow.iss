[Setup]
AppId=dev.glow.music
AppName=Glow
AppVersion={#GlowVersion}
DefaultDirName={localappdata}\Programs\Glow
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\Glow.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#StageDirectory}\Glow.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDirectory}\Tools\*"; DestDir: "{app}\Tools"; Flags: ignoreversion
Source: "{#StageDirectory}\Licenses\*"; DestDir: "{app}\Licenses"; Flags: ignoreversion
; Настройки из личного комплекта устанавливаются только при первом подключении.
Source: "{src}\Glow-Yandex.properties"; DestDir: "{userappdata}\Glow"; DestName: "Yandex.properties"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{autoprograms}\Glow"; Filename: "{app}\Glow.exe"; WorkingDir: "{app}"
