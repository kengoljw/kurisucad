@echo off
rem 取消 DWG/DXF 文件与本工具的关联（仅当前用户 HKCU）。
reg delete "HKCU\Software\Classes\.dwg" /f >nul 2>nul
reg delete "HKCU\Software\Classes\.dxf" /f >nul 2>nul
reg delete "HKCU\Software\Classes\KURISUcad.dwg" /f >nul 2>nul
reg delete "HKCU\Software\Classes\KURISUcad.dxf" /f >nul 2>nul
echo 已取消 DWG/DXF 文件关联。
pause
