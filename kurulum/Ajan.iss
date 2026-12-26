; Ajan'in tek dosyalik Windows kurucusu (Inno Setup 6). `paketle.ps1` hazirladigi klasorle cagirir.
#ifndef Kaynak
  #define Kaynak "..\dagitim\dosya"
#endif
#ifndef Surum
  #define Surum "0.1.0"
#endif

[Setup]
AppId={{6C0B7C1E-2C5D-4E0B-9B53-0A6A4B1F7D21}
AppName=Ajan
AppVersion={#Surum}
AppPublisher=Ajan
AppPublisherURL=https://github.com/MussoBenitolini82/AJAN
DefaultDirName={localappdata}\Programs\Ajan
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
LicenseFile={#Kaynak}\lisanslar\Ajan-MIT.txt
OutputDir=..\dagitim
OutputBaseFilename=Ajan-Kurulum-{#Surum}
SetupIconFile=..\crates\ajan\ajan.ico
UninstallDisplayIcon={app}\ajan.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
LZMAUseSeparateProcess=yes
CloseApplications=no

[Languages]
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
tr.Tam=Tam kurulum (önerilen)
en.Tam=Full installation (recommended)
tr.Ozel=Özel kurulum
en.Ozel=Custom installation
tr.Program=Ajan
en.Program=Ajan
tr.Duyma=Türkçe konuşmayı anlama
en.Duyma=Speech recognition
tr.Cuda=NVIDIA ekran kartıyla hızlı anlama
en.Cuda=Faster recognition on NVIDIA graphics cards
tr.Konusma=Doğal Türkçe sesli cevap
en.Konusma=Natural Turkish voice replies
tr.Baslangic=Windows açılınca Ajan da açılsın
en.Baslangic=Start Ajan with Windows
tr.Ac=Ajan'ı aç
en.Ac=Launch Ajan
tr.Acik=Ajan açık ve kapanmadı. Ajan'ı tepsi simgesinden kapatıp yeniden dene.
en.Acik=Ajan is still running. Close it from the tray icon and try again.
tr.Claude=Ajan'ın düşünmesi için Claude Code da gerekir. Bilgisayarında bulunamadı: claude.com/claude-code adresinden kurup bir kez giriş yapabilirsin. Uygulama açma, ses ve pencere gibi hazır komutlar onsuz da çalışır.
en.Claude=Ajan also needs Claude Code for open-ended tasks, and it was not found on this computer. You can install it from claude.com/claude-code and sign in once. Built-in commands work without it.

[Types]
Name: "tam"; Description: "{cm:Tam}"
Name: "ozel"; Description: "{cm:Ozel}"; Flags: iscustom

[Components]
Name: "program"; Description: "{cm:Program}"; Types: tam ozel; Flags: fixed
Name: "duyma"; Description: "{cm:Duyma}"; Types: tam
Name: "duyma\cuda"; Description: "{cm:Cuda}"; Types: tam; Flags: dontinheritcheck
Name: "konusma"; Description: "{cm:Konusma}"; Types: tam

[Tasks]
Name: "masaustu"; Description: "{cm:CreateDesktopIcon}"
Name: "baslangic"; Description: "{cm:Baslangic}"; Flags: unchecked

[Files]
Source: "{#Kaynak}\program\*"; DestDir: "{app}"; Components: program; Flags: ignoreversion
Source: "{#Kaynak}\lisanslar\*"; DestDir: "{app}\lisanslar"; Components: program; Flags: ignoreversion
Source: "{#Kaynak}\duyma\*"; DestDir: "{app}"; Components: duyma; Flags: ignoreversion
Source: "{#Kaynak}\cuda\*"; DestDir: "{app}"; Components: duyma\cuda; Flags: ignoreversion
Source: "{#Kaynak}\modeller\ema\*"; DestDir: "{app}\modeller\ema"; Components: konusma; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#Kaynak}\modeller\ggml-large-v3-turbo-q5_0.bin"; DestDir: "{app}\modeller"; Components: duyma; Flags: ignoreversion nocompression

[Icons]
Name: "{userprograms}\Ajan"; Filename: "{app}\ajan.exe"; WorkingDir: "{app}"; Check: KisayolIstenir
Name: "{userdesktop}\Ajan"; Filename: "{app}\ajan.exe"; WorkingDir: "{app}"; Tasks: masaustu
Name: "{userstartup}\Ajan"; Filename: "{app}\ajan.exe"; WorkingDir: "{app}"; Tasks: baslangic

[Run]
Filename: "{app}\ajan.exe"; Description: "{cm:Ac}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\modeller\ema"

[Code]
{ /KISAYOLSUZ: var olan Ajan kisayollarina dokunmadan deneme kurulumu. }
function KisayolIstenir: Boolean;
var
  I: Integer;
begin
  Result := True;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/KISAYOLSUZ') = 0 then
      Result := False;
end;

{ Dosya kullanimdayken yazmaya acilamaz. }
function Kullanimda: Boolean;
var
  F: TFileStream;
begin
  Result := False;
  if FileExists(ExpandConstant('{app}\ajan.exe')) then
    try
      F := TFileStream.Create(ExpandConstant('{app}\ajan.exe'), fmOpenReadWrite or fmShareExclusive);
      F.Free;
    except
      Result := True;
    end;
end;

{ Yalniz bu klasordeki Ajan duzgunce kapatilir; zorla sonlandirilmaz. }
function AjanKapandi: Boolean;
var
  Kod, I: Integer;
begin
  if Kullanimda then
  begin
    Exec(ExpandConstant('{app}\ajan.exe'), 'kapat', '', SW_HIDE, ewWaitUntilTerminated, Kod);
    for I := 1 to 60 do
    begin
      if not Kullanimda then
        Break;
      Sleep(500);
    end;
  end;
  Result := not Kullanimda;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not AjanKapandi then
    Result := CustomMessage('Acik');
end;

function InitializeUninstall: Boolean;
begin
  Result := AjanKapandi;
  if not Result then
    SuppressibleMsgBox(CustomMessage('Acik'), mbError, MB_OK, IDOK);
end;

function ClaudeVar: Boolean;
begin
  Result := (FileSearch('claude.exe', GetEnv('PATH')) <> '') or (FileSearch('claude.cmd', GetEnv('PATH')) <> '');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not ClaudeVar then
    SuppressibleMsgBox(CustomMessage('Claude'), mbInformation, MB_OK, IDOK);
end;
