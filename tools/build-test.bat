@echo off
rem Test build for yourself: personal zip (with your game files) + friend/server zip, no version bump.
rem Builds whatever the checkout has right now (main = the latest landed code). Output: dist\
cd /d "%~dp0.."
C:\python313\python.exe -I tools\scripts\package_personal.py --no-bump || goto :fail
C:\python313\python.exe -I tools\scripts\package_friend.py --no-build --no-bump || goto :fail
explorer dist
exit /b 0
:fail
echo.
echo Build failed - see the messages above.
pause
exit /b 1
