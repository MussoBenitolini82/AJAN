<#
.SYNOPSIS
    Ajan - Windows 11 Taşınabilir (Portable) Dağıtım Paketleyici

.DESCRIPTION
    kurulu\ altındaki güncel uygulama dosyalarını, kurulum\Ajan-Kur.ps1
    betiğini ve Türkçe OKU_BENI.txt dosyasını bir araya getirerek
    dagitim\Ajan-Portable\ klasörünü oluşturur.
    -Zip parametresi verilirse dagitim\Ajan-Portable.zip arşivini de üretir.

.PARAMETER Zip
    Belirtilirse dagitim\Ajan-Portable.zip dosyasını oluşturur.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\paketle.ps1
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\paketle.ps1 -Zip
#>

[CmdletBinding()]
param(
    [switch]$Zip
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
} catch {
    # Konsol yönlendirilmişse yoksay
}

$kokKlasor = $PSScriptRoot
$kuruluKlasor = Join-Path $kokKlasor "kurulu"
$kurulumBetigi = Join-Path $kokKlasor "kurulum\Ajan-Kur.ps1"
$dagitimKok = Join-Path $kokKlasor "dagitim"
$portableKlasor = Join-Path $dagitimKok "Ajan-Portable"
$zipYolu = Join-Path $dagitimKok "Ajan-Portable.zip"

# Ön kontroller
if (-not (Test-Path (Join-Path $kuruluKlasor "ajan.exe"))) {
    Write-Host "[HATA] $kuruluKlasor\ajan.exe bulunamadı. Önce uygulamayı derleyip kurulu klasörüne yerleştirin." -ForegroundColor Red
    exit 1
}
if (-not (Test-Path $kurulumBetigi)) {
    Write-Host "[HATA] Kurulum betiği bulunamadı: $kurulumBetigi" -ForegroundColor Red
    exit 1
}

Write-Host ""
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "  Ajan - Dağıtım Paketleme" -ForegroundColor Cyan
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "Kaynak : $kuruluKlasor"
Write-Host "Hedef  : $portableKlasor"
Write-Host ""

# Eski paket klasörünü temizle ve yeniden oluştur
if (Test-Path $portableKlasor) {
    Remove-Item -Path $portableKlasor -Recurse -Force
}
New-Item -ItemType Directory -Path $portableKlasor -Force | Out-Null

# Paketlenecek uygulama ve çalışma zamanı dosyaları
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
    $tamYol = Join-Path $kuruluKlasor $ad
    if (Test-Path $tamYol) {
        if ($gorulenAdlar.Add($ad)) {
            $kopyalanacaklar.Add((Get-Item $tamYol))
        }
    } elseif ($ad -eq "ajan.exe") {
        throw "Zorunlu dosya eksik: $tamYol"
    } else {
        Write-Host "[Uyarı] Temel dosya bulunamadı, atlanıyor: $ad" -ForegroundColor Yellow
    }
}

foreach ($desen in $ekDesenler) {
    $bulunanlar = Get-ChildItem -Path $kuruluKlasor -Filter $desen -File -ErrorAction SilentlyContinue
    foreach ($dosya in $bulunanlar) {
        if ($gorulenAdlar.Add($dosya.Name)) {
            $kopyalanacaklar.Add($dosya)
        }
    }
}

Write-Host "[1/3] Uygulama dosyaları kopyalanıyor ($($kopyalanacaklar.Count) dosya)..." -ForegroundColor Green
$toplamBayt = 0L
foreach ($dosya in $kopyalanacaklar) {
    Copy-Item -Path $dosya.FullName -Destination (Join-Path $portableKlasor $dosya.Name) -Force
    $toplamBayt += $dosya.Length
}

# Kurulum betiğini kopyala
Write-Host "[2/3] Kurulum betiği ve OKU_BENI.txt hazırlanıyor..." -ForegroundColor Green
Copy-Item -Path $kurulumBetigi -Destination (Join-Path $portableKlasor "Ajan-Kur.ps1") -Force

# OKU_BENI.txt oluştur (UTF-8)
$okuBeniIcerik = @"
Ajan - Windows 11 Taşınabilir Sürüm ve Kurulum Paketi
=====================================================

1. Doğrudan Çalıştırma (Taşınabilir Kullanım)
   Kurulum yapmadan kullanmak için bu klasördeki "ajan.exe" dosyasına çift tıklayın.

2. Kullanıcı Kurulumu (Önerilen - Yönetici İzni / UAC Gerektirmez)
   Ajan'ı %LOCALAPPDATA%\Programs\Ajan klasörüne kurmak ve Masaüstü + Başlat Menüsü
   kısayolları oluşturmak için PowerShell ile şu komutu çalıştırın:

     powershell -ExecutionPolicy Bypass -File .\Ajan-Kur.ps1

   Windows oturum açılışında otomatik başlamasını da isterseniz:

     powershell -ExecutionPolicy Bypass -File .\Ajan-Kur.ps1 -Baslangic

   (Alternatif olarak Ajan-Kur.ps1 dosyasına sağ tıklayıp "PowerShell ile Çalıştır"
   seçeneğini kullanabilirsiniz.)

3. Kaldırma
   %LOCALAPPDATA%\Programs\Ajan klasörünü ve Masaüstü / Başlat Menüsü / Başlangıç
   kısayollarını silmeniz yeterlidir.
"@

$okuBeniYolu = Join-Path $portableKlasor "OKU_BENI.txt"
[System.IO.File]::WriteAllText($okuBeniYolu, $okuBeniIcerik, [System.Text.UTF8Encoding]::new($true))

$toplamMb = [math]::Round($toplamBayt / 1MB, 2)

# İsteğe bağlı ZIP arşivi oluştur
if ($Zip) {
    Write-Host "[3/3] ZIP arşivi oluşturuluyor: $zipYolu" -ForegroundColor Green
    if (Test-Path $zipYolu) {
        Remove-Item -Path $zipYolu -Force
    }
    Compress-Archive -Path (Join-Path $portableKlasor "*") -DestinationPath $zipYolu -CompressionLevel Optimal -Force
    $zipMb = [math]::Round((Get-Item $zipYolu).Length / 1MB, 2)
} else {
    Write-Host "[3/3] -Zip belirtilmediği için arşiv adımı atlandı." -ForegroundColor DarkGray
}

# Özet
Write-Host ""
Write-Host "========================================" -ForegroundColor Green
Write-Host "  Paketleme tamamlandı!" -ForegroundColor Green
Write-Host "========================================" -ForegroundColor Green
Write-Host "Taşınabilir Klasör : $portableKlasor"
Write-Host "Paketlenen Dosya   : $($kopyalanacaklar.Count) ikili/DLL + Ajan-Kur.ps1 + OKU_BENI.txt ($toplamMb MB)"
if ($Zip) {
    Write-Host "ZIP Arşivi         : $zipYolu ($zipMb MB)"
} else {
    Write-Host "İpucu              : ZIP oluşturmak için '.\paketle.ps1 -Zip' şeklinde çalıştırın." -ForegroundColor DarkGray
}
Write-Host ""
