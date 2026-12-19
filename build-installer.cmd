@echo off
rem This Source Code Form is subject to the terms of the Mozilla Public
rem License, v. 2.0. If a copy of the MPL was not distributed with this
rem file, You can obtain one at https://mozilla.org/MPL/2.0/.
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
if not defined LIBCLANG_PATH set "LIBCLANG_PATH=%ProgramFiles%\LLVM\bin"
rem Keep the build machine's user folder out of __FILE__ strings in C and C++ dependencies.
if not defined CFLAGS set "CFLAGS=/d1trimfile:%USERPROFILE%\"
if not defined CXXFLAGS set "CXXFLAGS=/d1trimfile:%USERPROFILE%\"

set "CRT="
if defined VCToolsRedistDir call :findcrt "%VCToolsRedistDir%"
if defined CRT goto found
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" goto missing
for /f "usebackq delims=" %%I in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do (
    for /f "delims=" %%V in ('dir /b /ad /o-n "%%I\VC\Redist\MSVC\14.*"') do if not defined CRT call :findcrt "%%I\VC\Redist\MSVC\%%V"
)
if not defined CRT goto missing
:found
echo Using "%CRT%"
set "TARGET="
for /f "delims=" %%T in ('powershell.exe -NoProfile -NonInteractive -Command "(cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory"') do set "TARGET=%%T"
if not defined TARGET exit /b 1

set "FLAGS=target.'cfg(windows)'.rustflags=['--remap-path-prefix=%USERPROFILE%=~','--remap-path-prefix=%CD%=ren'"
cargo build --release -p ren --config "%FLAGS%]" || exit /b 1
rem Keep setup independent of any machine-wide VC runtime. Explicit target excludes host tools.
set "TRIPLE=x86_64-pc-windows-msvc"
cargo build --release -p ren-setup --target %TRIPLE% --config "%FLAGS%,'-Ctarget-feature=+crt-static']" || exit /b 1
"%TARGET%\%TRIPLE%\release\ren-pack.exe" "%TARGET%\release\ren.exe" "%CRT%" dist
exit /b %errorlevel%

:findcrt
for /d %%C in ("%~1\x64\Microsoft.VC*.CRT") do if exist "%%C\msvcp140.dll" if exist "%%C\vcruntime140.dll" if exist "%%C\vcruntime140_1.dll" set "CRT=%%C"
exit /b 0

:missing
echo Cannot find the x64 Visual C++ runtime. Set VCToolsRedistDir to the MSVC redistributable folder. 1>&2
exit /b 1
