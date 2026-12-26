<#
.SYNOPSIS
    Ajan'ı tek dosyalık Windows kurucusuna (dagitim\Ajan-Kurulum-<sürüm>.exe) dönüştürür.

.DESCRIPTION
    Programı, konuşma tanımayı (whisper.cpp + model), NVIDIA hızlandırmasını ve EMA sesini kendi Python'uyla
    dagitim\dosya altında toplar, sonra Inno Setup ile paketler. İndirme yapmaz; eksik dosya varsa durur.

    Gerekenler: Rust, Inno Setup 6, Visual Studio 2022 C++ yeniden dağıtılabilir dosyaları,
    kurulu\ (ajan_ses, whisper, ggml ve CUDA DLL'leri), ucuncu\cpu (ses-dll\derle_cpu.bat), modeller\ (whisper modeli ve ema).

.PARAMETER YalnizHazirla
    Klasörü hazırlar, kurucuyu üretmez.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\paketle.ps1
#>
[CmdletBinding()]
param([switch]$YalnizHazirla)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$kok = $PSScriptRoot
$kurulu = Join-Path $kok 'kurulu'
$model = Join-Path $kok 'modeller'
$dagitim = Join-Path $kok 'dagitim'
$dosya = Join-Path $dagitim 'dosya'
$hedef = Join-Path $dagitim 'derleme'

function Kopyala([string]$klasor, [string[]]$adlar, [string]$yer) {
    $y = Join-Path $dosya $yer
    New-Item -ItemType Directory -Force $y | Out-Null
    foreach ($a in $adlar) { Copy-Item -LiteralPath (Join-Path $klasor $a) -Destination $y -Force }
}

# robocopy 8'den küçük kodlarda başarılıdır.
function Aynala([string]$nereden, [string]$nereye, [string[]]$secenek) {
    & robocopy $nereden $nereye /MIR /NFL /NDL /NJH /NJS /NP @secenek | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "Kopyalanamadı: $nereden" }
}

# Yayımlanan programda derleyenin klasör yolları ve kullanıcı adı görünmesin.
$ev = $env:USERPROFILE
$eskiHedef, $eskiBayrak = $env:CARGO_TARGET_DIR, $env:CARGO_ENCODED_RUSTFLAGS
try {
    $env:CARGO_TARGET_DIR = $hedef
    $env:CARGO_ENCODED_RUSTFLAGS = @("$ev\.cargo=cargo", "$ev\.rustup=rustup", "$ev=ev", "$kok=ajan" | ForEach-Object { "--remap-path-prefix=$_" }) -join [char]0x1f
    Push-Location $kok
    $ErrorActionPreference = 'Continue'
    & cargo build --release -p ajan --locked
    $kod = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($kod -ne 0) { throw 'Derlenemedi.' }
} finally {
    Pop-Location
    $env:CARGO_TARGET_DIR, $env:CARGO_ENCODED_RUSTFLAGS = $eskiHedef, $eskiBayrak
}
$exe = Join-Path $hedef 'release\ajan.exe'
$icerik = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
if ($icerik.IndexOf($ev, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw 'ajan.exe içinde kullanıcı klasörünün yolu var.' }

Kopyala (Split-Path $exe) @('ajan.exe') 'program'
Kopyala $kurulu @('WebView2Loader.dll') 'program'
Kopyala $kurulu @('ajan_ses.dll', 'whisper.dll', 'ggml.dll', 'ggml-base.dll') 'duyma'
# Ekran kartı yoksa ggml işlemciye en uygun arka ucu seçer; yalnız x64 kalırsa konuşma dakikalarca çözülür.
$cpu = @(Get-Item (Join-Path $kok 'ucuncu\cpu\ggml-cpu-*.dll') -ErrorAction SilentlyContinue)
if ($cpu.Name -notcontains 'ggml-cpu-haswell.dll') { throw 'İşlemci arka uçları eksik: önce ses-dll\derle_cpu.bat çalıştırın.' }
Kopyala (Join-Path $kok 'ucuncu\cpu') $cpu.Name 'duyma'
Kopyala $kurulu @('ggml-cuda.dll', 'cublas64_12.dll', 'cublasLt64_12.dll', 'cudart64_12.dll') 'cuda'
Kopyala $model @('ggml-large-v3-turbo-q5_0.bin') 'modeller'

$vs = Get-Item "$env:ProgramFiles\Microsoft Visual Studio\2022\*\VC\Redist\MSVC\*\x64\Microsoft.VC143.CRT" | Sort-Object FullName | Select-Object -Last 1
if (-not $vs) { throw 'Visual C++ yeniden dağıtılabilir dosyaları bulunamadı.' }
Kopyala $vs.FullName @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') 'duyma'
Kopyala (Join-Path $vs.Parent.FullName 'Microsoft.VC143.OpenMP') @('vcomp140.dll') 'duyma'

# Python ortamı (venv) kurulduğu bilgisayara bağlıdır; yerine asıl Python taşınabilir olarak kopyalanır.
$ema = Join-Path $model 'ema'
$py = ((Get-Content (Join-Path $ema 'ortam\pyvenv.cfg')) -match '^home\s*=')[0].Split('=', 2)[1].Trim()
$ortam = Join-Path $dosya 'modeller\ema\ortam'
$surum = [string](Get-Item (Join-Path $py 'python3??.dll') | Select-Object -First 1).Name
Kopyala $ema @('ema.pt', 'decoder.pt', 'config.json', 'cmudict.dict') 'modeller\ema'
Kopyala $py @('python.exe', 'python3.dll', $surum, 'vcruntime140.dll', 'vcruntime140_1.dll', 'LICENSE.txt') 'modeller\ema\ortam'
Aynala (Join-Path $py 'DLLs') (Join-Path $ortam 'DLLs') @('/XF', '_tkinter.pyd', 'tcl86t.dll', 'tk86t.dll')
$paket = Join-Path $ema 'ortam\Lib\site-packages'
Aynala (Join-Path $py 'Lib') (Join-Path $ortam 'Lib') @('/E', '/XD', 'site-packages', 'test', 'idlelib', 'tkinter', 'ensurepip', 'turtledemo', '__pycache__')
Aynala $paket (Join-Path $ortam 'Lib\site-packages') @('/XF', '*.lib', 'direct_url.json', '/XD', '__pycache__', "$paket\torch\include", "$paket\torch\bin", "$paket\pip", 'pip-*')
# Önceden derlenir: yoksa ses, kurulumdan sonraki ilk açılışta çok geç yüklenir. Yollar göreli yazılır.
& (Join-Path $ortam 'python.exe') -I -m compileall -q -f -j 0 --invalidation-mode unchecked-hash -s $ortam (Join-Path $ortam 'Lib') | Out-Null
if (-not (Test-Path (Join-Path $ortam 'Lib\site-packages\torch\__pycache__'))) { throw 'Python dosyaları derlenemedi.' }

Kopyala $kok @('UCUNCU_TARAF.md') 'lisanslar'
Copy-Item (Join-Path $kok 'LICENSE') (Join-Path $dosya 'lisanslar\Ajan-MIT.txt') -Force
Copy-Item (Join-Path $kok 'lisanslar\*.txt') (Join-Path $dosya 'lisanslar') -Force
if ($YalnizHazirla) { Write-Host "Hazır: $dosya"; exit 0 }

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 kurulu değil (jrsoftware.org).' }
$no = [regex]::Match((Get-Content (Join-Path $kok 'Cargo.toml') -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
& $iscc /Qp "/DSurum=$no" "/DKaynak=$dosya" (Join-Path $kok 'kurulum\Ajan.iss')
if ($LASTEXITCODE -ne 0) { throw 'Kurucu üretilemedi.' }
Get-Item (Join-Path $dagitim "Ajan-Kurulum-$no.exe") | Select-Object FullName, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB) } } | Format-List
