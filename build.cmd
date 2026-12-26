@echo off
cd /d "%~dp0"
echo Getting ready...
call npm ci || goto :failed
call npm run build || goto :failed
echo.
echo Done. The installer is in the "release" folder.
pause
exit /b 0
:failed
echo.
echo It could not be built. Check the message above.
pause
exit /b 1
