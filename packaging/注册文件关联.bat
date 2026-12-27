@echo off
rem 把 DWG/DXF 文件关联到本目录的 kurisucad.exe
rem 只写当前用户的 HKCU，不需要管理员权限。
rem 首次注册前会把 HKCU 下 .dwg/.dxf 的原默认值备份到 data\assoc-backup.txt，
rem 之后用「取消文件关联.bat」可还原，不丢失原有天正/中望等关联。
setlocal
set "EXE=%~dp0kurisucad.exe"
if not exist "%EXE%" (
  echo 找不到 kurisucad.exe，请把本脚本与 kurisucad.exe 放在同一目录。
  pause
  exit /b 1
)
set "BACKUP=%~dp0data\assoc-backup.txt"
if not exist "%~dp0data" mkdir "%~dp0data"
if not exist "%BACKUP%" call :backup_registry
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
echo 已注册 DWG/DXF 文件关联（仅当前用户）。原有 .dwg/.dxf 关联已备份到 data\assoc-backup.txt。
echo 现在双击图纸会用 KURISUcad 打开。
pause
exit /b 0

:backup_registry
rem 通过 PowerShell 读取原默认值，避免含空格/引号/& 的命令串被 cmd 二次解析。
powershell -NoProfile -Command "$lines = @('# KURISUcad association backup'); foreach ($e in @('dwg','dxf')) { $k = 'Registry::HKEY_CURRENT_USER\Software\Classes\.' + $e; $v = '__NONE__'; if (Test-Path -LiteralPath $k) { $d = (Get-Item -LiteralPath $k).GetValue(''); if ($null -ne $d) { $v = [string]$d } }; $lines += ($e + '=' + $v) }; Set-Content -LiteralPath $env:BACKUP -Value $lines -Encoding Default"
exit /b 0
