@echo off
cd /d "e:\历史粘贴-tauri"
C:\Progra~1\nodejs\npm.cmd run tauri build
copy "e:\历史粘贴-tauri\src-tauri\target\release\app.exe" "C:\Users\云淡\Desktop\财务小秘书.exe"
echo Done!
