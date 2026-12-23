@echo off
setlocal
cd /d "%~dp0"
set "binary=edgeforager.exe"
if exist Cargo.toml (
    cargo build --release --locked --bin edgeforager || goto fail
    set "binary=target\release\edgeforager.exe"
)
set "dest=%LOCALAPPDATA%\Programs\EdgeForager"
if not exist "%dest%" mkdir "%dest%" || goto fail
copy /Y "%binary%" "%dest%\edgeforager.exe" >nul || goto fail
xcopy /I /Y /E config "%dest%\config" >nul || goto fail
echo Installed. Run "%dest%\edgeforager.exe" live to start again.
"%dest%\edgeforager.exe" live --setup || goto fail
pause
exit /b 0
:fail
echo Setup did not finish. Review the message above and run Install.cmd again.
pause
exit /b 1
