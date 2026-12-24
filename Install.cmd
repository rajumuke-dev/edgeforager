@echo off
setlocal
cd /d "%~dp0" || goto fail
set "binary=.\edgeforager.exe"
if exist Cargo.toml (
    cargo build --release --locked --target-dir target --bin edgeforager || goto fail
    set "binary=target\release\edgeforager.exe"
)
"%binary%" live --help >nul || (
    echo Cannot run this build. Choose a Windows package for %PROCESSOR_ARCHITECTURE%.
    goto fail
)
set "dest=%LOCALAPPDATA%\Programs\EdgeForager"
if not exist "%dest%" mkdir "%dest%" || goto fail
copy /Y "%binary%" "%dest%\edgeforager.exe" >nul || goto fail
echo EdgeForager installed for Windows (%PROCESSOR_ARCHITECTURE%). Open Setup.cmd to start the guided setup wizard.
if not defined CI pause
exit /b 0
:fail
echo Installation failed. Close any running EdgeForager dashboard with live stop before updating.
if not defined CI pause
exit /b 1
