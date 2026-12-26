@echo off
rem 取消 DWG/DXF 文件与本工具的关联（当前用户 HKCU）。
rem 若存在 data\assoc-backup.txt（注册时备份的原关联），先还原再删除备份。
setlocal
set "BACKUP=%~dp0data\assoc-backup.txt"
if exist "%BACKUP%" (
  call :restore_backup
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

:restore_backup
rem 通过 PowerShell 还原原默认值，避免含空格/引号/& 的命令串被 cmd 二次解析。
powershell -NoProfile -Command "$lines = Get-Content -LiteralPath $env:BACKUP -Encoding Default; foreach ($line in $lines) { $p = $line -split '=', 2; if ($p.Count -eq 2 -and ($p[0] -eq 'dwg' -or $p[0] -eq 'dxf')) { $k = 'Registry::HKEY_CURRENT_USER\Software\Classes\.' + $p[0]; if ($p[1] -eq '__NONE__') { Remove-Item -LiteralPath $k -ErrorAction SilentlyContinue } else { if (-not (Test-Path -LiteralPath $k)) { New-Item -Path $k -Force | Out-Null }; Set-ItemProperty -LiteralPath $k -Name '(default)' -Value $p[1] } } }"
exit /b 0
