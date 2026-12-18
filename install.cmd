@echo off
setlocal
title MacSlide installer

rem MacSlide online installer: downloads install.ps1 from the latest GitHub
rem release and runs it. Extra arguments are passed through, e.g.
rem   install.cmd -NoLaunch -NoAutostart
rem Set MACSLIDE_REPO to install from a fork.

if "%MACSLIDE_REPO%"=="" (set "REPO=1ucent/macslide") else (set "REPO=%MACSLIDE_REPO%")
set "PS=powershell -NoProfile -ExecutionPolicy Bypass"
set "URL=https://github.com/%REPO%/releases/latest/download/install.ps1"
set "DST=%TEMP%\MacSlide-install.ps1"

echo Downloading MacSlide installer from %URL% ...
%PS% -Command "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -UseBasicParsing -Uri '%URL%' -OutFile '%DST%'"
if errorlevel 1 goto fail

%PS% -File "%DST%" %*
if errorlevel 1 goto fail
goto :eof

:fail
echo.
echo MacSlide installer failed. Check your internet connection or visit:
echo   https://github.com/%REPO%/releases
exit /b 1
