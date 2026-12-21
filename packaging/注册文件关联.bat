@echo off
rem 将 DWG/DXF 文件关联到本目录的 cadview.exe
rem 只写当前用户注册表 HKCU，不需要管理员权限。
setlocal
set "EXE=%~dp0cadview.exe"
if not exist "%EXE%" (
  echo 找不到 cadview.exe，请把本脚本和 cadview.exe 放在同一目录。
  pause
  exit /b 1
)
set "ICON=\"%EXE%\",0"
set "CMD=\"%EXE%\" \"%%1\""

reg add "HKCU\Software\Classes\.dwg" /ve /t REG_SZ /d "KURISUcad.dwg" /f >nul
reg add "HKCU\Software\Classes\.dxf" /ve /t REG_SZ /d "KURISUcad.dxf" /f >nul
reg add "HKCU\Software\Classes\KURISUcad.dwg" /ve /t REG_SZ /d "DWG 图纸" /f >nul
reg add "HKCU\Software\Classes\KURISUcad.dxf" /ve /t REG_SZ /d "DXF 图纸" /f >nul
reg add "HKCU\Software\Classes\KURISUcad.dwg\DefaultIcon" /ve /t REG_SZ /d "%ICON%" /f >nul
reg add "HKCU\Software\Classes\KURISUcad.dxf\DefaultIcon" /ve /t REG_SZ /d "%ICON%" /f >nul
reg add "HKCU\Software\Classes\KURISUcad.dwg\shell\open\command" /ve /t REG_SZ /d "%CMD%" /f >nul
reg add "HKCU\Software\Classes\KURISUcad.dxf\shell\open\command" /ve /t REG_SZ /d "%CMD%" /f >nul
echo 已注册 DWG/DXF 文件关联（仅当前用户）。双击图纸即可用 KURISUcad 打开。
pause
