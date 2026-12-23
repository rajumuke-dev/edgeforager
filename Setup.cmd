@echo off
setlocal
set "exe=%LOCALAPPDATA%\Programs\EdgeForager\edgeforager.exe"
if not exist "%exe%" (
    echo Run Install.cmd first.
    pause
    exit /b 1
)
"%exe%" live --setup
set "result=%errorlevel%"
pause
exit /b %result%
