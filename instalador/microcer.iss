; Instalador de Microcer Downloader. Se genera con instalador\empaquetar.ps1.
#ifndef Version
  #error Usa instalador\empaquetar.ps1
#endif
#define Nombre "Microcer Downloader"
#define Programa "MicrocerDownloader.exe"

[Setup]
; Identifica la app entre versiones: no cambiarlo nunca.
AppId={{7E0B5C1D-3C0A-4B57-9E55-6A1D6C2F8B43}
AppName={#Nombre}
AppVersion={#Version}
AppPublisher=Arian Cerna
AppPublisherURL=https://github.com/ariancerna/microcer-downloader
AppSupportURL=https://github.com/ariancerna/microcer-downloader/issues
VersionInfoVersion={#Version}
; Solo para el usuario actual: no pide permisos de administrador.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Nombre}
DisableProgramGroupPage=yes
DisableDirPage=auto
UninstallDisplayIcon={app}\{#Programa}
UninstallDisplayName={#Nombre}
SetupIconFile=..\assets\microcer_icono.ico
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; La app crea este candado al abrirse (sistema::es_unica).
AppMutex=Local\MicrocerDownloader
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename=MicrocerDownloader-{#Version}-instalador

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "escritorio"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "{#Origen}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Nombre}"; Filename: "{app}\{#Programa}"
Name: "{autodesktop}\{#Nombre}"; Filename: "{app}\{#Programa}"; Tasks: escritorio

[Run]
Filename: "{app}\{#Programa}"; Description: "{cm:LaunchProgram,{#Nombre}}"; Flags: nowait postinstall skipifsilent

[Code]
// Los datos solo se borran si el usuario lo acepta, y solo lo que creó la app.
procedure CurUninstallStepChanged(Paso: TUninstallStep);
var
  Datos: String;
begin
  if Paso <> usPostUninstall then
    Exit;
  Datos := ExpandConstant('{localappdata}\{#Nombre}');
  if not DirExists(Datos) or UninstallSilent then
    Exit;
  if MsgBox('¿Borrar también tus ajustes, el historial y los componentes que descargó la app?' + #13#10#13#10 +
    'Tus videos y tu música no se tocan.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then
    Exit;
  DelTree(Datos + '\herramientas', True, True, True);
  DelTree(Datos + '\miniaturas', True, True, True);
  DelTree(Datos + '\*.json', False, True, False);
  DeleteFile(Datos + '\errores.txt');
  RemoveDir(Datos);
end;
