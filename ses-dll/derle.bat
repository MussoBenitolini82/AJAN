@echo off
set ROOT=%~dp0..
call "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1
cl.exe /nologo /O2 /MT /LD /utf-8 ^
  /I "%ROOT%\ucuncu\whisper.cpp\include" ^
  /I "%ROOT%\ucuncu\whisper.cpp\ggml\include" ^
  "%ROOT%\ses-dll\ajan_ses.c" ^
  /Fo"%TEMP%\ajan_ses.obj" ^
  /Fe"%ROOT%\kurulu\ajan_ses.dll" ^
  /link /IMPLIB:"%TEMP%\ajan_ses.lib" || exit /b 1
del /q "%TEMP%\ajan_ses.obj" "%TEMP%\ajan_ses.lib" "%TEMP%\ajan_ses.exp" >nul 2>&1
echo Derleme tamam: %ROOT%\kurulu\ajan_ses.dll
