<#
.SYNOPSIS
    Ajan - Windows 11 Kullanıcı Düzeyinde Tek Tık Kurulum Betiği (Yönetici / UAC gerektirmez)

.DESCRIPTION
    Ajan uygulamasını ve yanındaki çalışma zamanı DLL dosyalarını
    %LOCALAPPDATA%\Programs\Ajan klasörüne kurar; Masaüstü, Başlat Menüsü
    ve isteğe bağlı olarak Başlangıç (-Baslangic) kısayollarını oluşturur.

.PARAMETER Baslangic
    Belirtilirse Windows oturum açılışında otomatik başlaması için
    Başlangıç (Startup) klasörüne de kısayol ekler.

.PARAMETER HedefKlasor
    Kurulum dizinini özelleştirmek için kullanılır.
    Varsayılan: %LOCALAPPDATA%\Programs\Ajan

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\Ajan-Kur.ps1
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\Ajan-Kur.ps1 -Baslangic
#>

[CmdletBinding()]
param(
    [switch]$Baslangic,
    [string]$HedefKlasor = (Join-Path $env:LOCALAPPDATA "Programs\Ajan")
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
} catch {
    # Konsol yönlendirilmişse yoksay
}

# Kaynak klasörü belirle: öncelikle betiğin bulunduğu klasör, yoksa ..\kurulu
$kaynakKlasor = $PSScriptRoot
if (-not (Test-Path (Join-Path $kaynakKlasor "ajan.exe"))) {
    $yedekKaynak = Join-Path (Split-Path $PSScriptRoot -Parent) "kurulu"
    if (Test-Path (Join-Path $yedekKaynak "ajan.exe")) {
        $kaynakKlasor = $yedekKaynak
    } else {
        Write-Host ""
        Write-Host "[HATA] ajan.exe bulunamadı!" -ForegroundColor Red
        Write-Host "Lütfen Ajan-Kur.ps1 betiğini ajan.exe dosyasının bulunduğu klasörden çalıştırın." -ForegroundColor Yellow
        exit 1
    }
}

Write-Host ""
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "  Ajan - Kullanıcı Kurulumu (Windows 11)" -ForegroundColor Cyan
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "Kaynak : $kaynakKlasor"
Write-Host "Hedef  : $HedefKlasor"
Write-Host ""

# Çalışan bir ajan.exe süreci varsa dosya kilidini önlemek için kapat
$calisanSurecler = Get-Process -Name "ajan" -ErrorAction SilentlyContinue
if ($calisanSurecler) {
    Write-Host "[Bilgi] Çalışan Ajan uygulaması kapatılıyor..." -ForegroundColor Yellow
    $calisanSurecler | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
}

# Hedef klasörü oluştur
if (-not (Test-Path $HedefKlasor)) {
    New-Item -ItemType Directory -Path $HedefKlasor -Force | Out-Null
}

# Kopyalanacak dosya listesini topla
$temelDosyalar = @(
    "ajan.exe",
    "WebView2Loader.dll",
    "ajan_ses.dll"
)

$ekDesenler = @(
    "whisper.dll",
    "ggml*.dll",
    "cublas*.dll",
    "cudart*.dll"
)

$kopyalanacaklar = New-Object System.Collections.Generic.List[System.IO.FileInfo]
$gorulenAdlar = New-Object System.Collections.Generic.HashSet[string]([System.StringComparer]::OrdinalIgnoreCase)

foreach ($ad in $temelDosyalar) {
    $tamYol = Join-Path $kaynakKlasor $ad
    if (Test-Path $tamYol) {
        if ($gorulenAdlar.Add($ad)) {
            $kopyalanacaklar.Add((Get-Item $tamYol))
        }
    } elseif ($ad -eq "ajan.exe") {
        throw "Zorunlu dosya eksik: $tamYol"
    } else {
        Write-Host "[Uyarı] İsteğe bağlı/yardımcı temel dosya bulunamadı, atlanıyor: $ad" -ForegroundColor Yellow
    }
}

foreach ($desen in $ekDesenler) {
    $bulunanlar = Get-ChildItem -Path $kaynakKlasor -Filter $desen -File -ErrorAction SilentlyContinue
    foreach ($dosya in $bulunanlar) {
        if ($gorulenAdlar.Add($dosya.Name)) {
            $kopyalanacaklar.Add($dosya)
        }
    }
}

Write-Host "[1/2] Dosyalar kopyalanıyor ($($kopyalanacaklar.Count) dosya)..." -ForegroundColor Green
$toplamBayt = 0L
foreach ($dosya in $kopyalanacaklar) {
    $hedefYol = Join-Path $HedefKlasor $dosya.Name
    Copy-Item -Path $dosya.FullName -Destination $hedefYol -Force
    Unblock-File -Path $hedefYol -ErrorAction SilentlyContinue
    $toplamBayt += $dosya.Length
}
$toplamMb = [math]::Round($toplamBayt / 1MB, 2)

# Kısayolları oluştur (WScript.Shell COM - yönetici izni gerekmez)
Write-Host "[2/2] Kısayollar oluşturuluyor..." -ForegroundColor Green
$hedefExe = Join-Path $HedefKlasor "ajan.exe"
$wsh = New-Object -ComObject WScript.Shell

function New-AjanKisayol {
    param(
        [Parameter(Mandatory = $true)][string]$KisayolYolu,
        [Parameter(Mandatory = $true)][string]$Hedef,
        [Parameter(Mandatory = $true)][string]$CalismaDizini
    )
    $kisayol = $wsh.CreateShortcut($KisayolYolu)
    $kisayol.TargetPath = $Hedef
    $kisayol.WorkingDirectory = $CalismaDizini
    $kisayol.IconLocation = "$Hedef,0"
    $kisayol.Description = "Ajan"
    $kisayol.Save()
}

$olusturulanKisayollar = New-Object System.Collections.Generic.List[string]

$masaustuYolu = Join-Path ([Environment]::GetFolderPath("Desktop")) "Ajan.lnk"
New-AjanKisayol -KisayolYolu $masaustuYolu -Hedef $hedefExe -CalismaDizini $HedefKlasor
$olusturulanKisayollar.Add("Masaüstü       : $masaustuYolu")

$baslatYolu = Join-Path ([Environment]::GetFolderPath("Programs")) "Ajan.lnk"
New-AjanKisayol -KisayolYolu $baslatYolu -Hedef $hedefExe -CalismaDizini $HedefKlasor
$olusturulanKisayollar.Add("Başlat Menüsü  : $baslatYolu")

if ($Baslangic) {
    $baslangicYolu = Join-Path ([Environment]::GetFolderPath("Startup")) "Ajan.lnk"
    New-AjanKisayol -KisayolYolu $baslangicYolu -Hedef $hedefExe -CalismaDizini $HedefKlasor
    $olusturulanKisayollar.Add("Başlangıç      : $baslangicYolu")
}

# Tamamlanma özeti
Write-Host ""
Write-Host "========================================" -ForegroundColor Green
Write-Host "  Kurulum başarıyla tamamlandı!" -ForegroundColor Green
Write-Host "========================================" -ForegroundColor Green
Write-Host "Kurulum Dizini : $HedefKlasor"
Write-Host "Kopyalanan     : $($kopyalanacaklar.Count) dosya ($toplamMb MB)"
foreach ($satir in $olusturulanKisayollar) {
    Write-Host $satir
}
Write-Host ""
if (-not $Baslangic) {
    Write-Host "İpucu: Windows açılışında otomatik başlatmak için betiği -Baslangic parametresiyle çalıştırabilirsiniz." -ForegroundColor DarkGray
}
Write-Host "Not  : Kurulum yalnızca geçerli kullanıcı için yapıldı (yönetici izni gerekmedi)." -ForegroundColor DarkGray
Write-Host ""
