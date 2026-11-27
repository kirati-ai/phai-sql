@echo off
rem Builds probe.exe for x86 (DB Browser's sqlcipher.dll is 32-bit). Called by tests/sqlcipher.rs.
rem %1: the output folder.
call "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvarsall.bat" x86 >nul || exit /b 1
cl /nologo /O2 "%~dp0probe.c" /Fe:"%~1\probe.exe" /Fo:"%~1\probe.obj" >nul || exit /b 1
