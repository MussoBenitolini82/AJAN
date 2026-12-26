@echo off
rem NVIDIA karti olmayan bilgisayarlar icin whisper.cpp islemci arka uclari (AVX, AVX2, AVX512...).
rem ggml acilista islemciye uygun olani kendisi secer. Cikti: ucuncu\cpu
setlocal
set ROOT=%~dp0..
set VS=C:\Program Files\Microsoft Visual Studio\2022\Community
call "%VS%\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1
set PATH=%VS%\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin;%VS%\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja;%PATH%
cmake -S "%ROOT%\ucuncu\whisper.cpp" -B "%ROOT%\ucuncu\cpu-derleme" -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON ^
  -DGGML_BACKEND_DL=ON -DGGML_CPU_ALL_VARIANTS=ON -DGGML_NATIVE=OFF -DWHISPER_BUILD_EXAMPLES=OFF -DWHISPER_BUILD_TESTS=OFF || exit /b 1
cmake --build "%ROOT%\ucuncu\cpu-derleme" || exit /b 1
if not exist "%ROOT%\ucuncu\cpu" mkdir "%ROOT%\ucuncu\cpu"
copy /y "%ROOT%\ucuncu\cpu-derleme\bin\ggml-cpu-*.dll" "%ROOT%\ucuncu\cpu\" >nul || exit /b 1
echo Derleme tamam: %ROOT%\ucuncu\cpu
