@echo off
setlocal
set "exe=%LOCALAPPDATA%\Programs\EdgeForager\edgeforager.exe"
if not exist "%exe%" (
    echo Run Install.cmd first.
    if not defined CI pause
    exit /b 1
)
"%exe%" live --setup
set "result=%errorlevel%"
if not defined CI pause
exit /b %result%
