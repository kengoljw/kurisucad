@echo off
rem 取消 DWG/DXF 文件与本工具的关联（当前用户 HKCU）。
rem 若存在 data\assoc-backup.txt（注册时备份的原关联），先还原再删除备份。
setlocal
set "BACKUP=%~dp0data\assoc-backup.txt"
if exist "%BACKUP%" (
  for /f "usebackq tokens=1,* delims==" %%A in ("%BACKUP%") do (
    if /i not "%%A"=="#" (
      if /i "%%A"=="dwg" call :restore_one dwg "%%B"
      if /i "%%A"=="dxf" call :restore_one dxf "%%B"
    )
  )
  del "%BACKUP%" >nul 2>nul
) else (
  reg delete "HKCU\Software\Classes\.dwg" /f >nul 2>nul
  reg delete "HKCU\Software\Classes\.dxf" /f >nul 2>nul
)
reg delete "HKCU\Software\Classes\KURISUcad.dwg" /f >nul 2>nul
reg delete "HKCU\Software\Classes\KURISUcad.dxf" /f >nul 2>nul
echo 已取消 DWG/DXF 文件关联。
pause
exit /b 0

:restore_one
set "EXT=%~1"
set "VAL=%~2"
if /i "%VAL%"=="__NONE__" (
  reg delete "HKCU\Software\Classes\.%EXT%" /f >nul 2>nul
) else (
  reg add "HKCU\Software\Classes\.%EXT%" /ve /t REG_SZ /d "%VAL%" /f >nul
)
exit /b 0
