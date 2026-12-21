# 打包 cadview 绿色版：构建 release + 侧车，组装 dist\cadview\ 并打 zip。
# 用法：powershell -ExecutionPolicy Bypass -File scripts\package.ps1 [-SkipBuild]
param([switch]$SkipBuild)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $SkipBuild) {
    Write-Host "==> 构建侧车 gocad.exe（纯静态）"
    Push-Location (Join-Path $root "vendor-engine")
    $env:CGO_ENABLED = "0"
    $env:GOOS = "windows"
    $env:GOARCH = "amd64"
    & go build -trimpath -ldflags "-s -w" -o ../gocad.exe ./cmd/cadscene/
    if ($LASTEXITCODE -ne 0) { throw "go build failed" }
    Pop-Location

    Write-Host "==> 构建主程序 cadview.exe（release，静态 CRT）"
    & cargo build --release -p cv-app --bin cadview
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$distRoot = Join-Path $root "dist"
$pkg = Join-Path $distRoot "cadview"
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
New-Item -ItemType Directory -Force $pkg | Out-Null
New-Item -ItemType Directory -Force (Join-Path $pkg "LICENSES") | Out-Null

Copy-Item (Join-Path $root "target\release\cadview.exe") $pkg
Copy-Item (Join-Path $root "gocad.exe") $pkg
Copy-Item (Join-Path $root "engine.json") $pkg
Copy-Item (Join-Path $root "vendor-engine\LICENSE") (Join-Path $pkg "LICENSES\Apache-2.0-go-cad.txt")
Get-ChildItem (Join-Path $root "packaging\LICENSES") -File | ForEach-Object { Copy-Item $_.FullName (Join-Path $pkg "LICENSES") }
Copy-Item (Join-Path $root "packaging\THIRD_PARTY_NOTICES.txt") $pkg
Copy-Item (Join-Path $root "packaging\使用说明.txt") $pkg
Copy-Item (Join-Path $root "packaging\注册文件关联.bat") $pkg
Copy-Item (Join-Path $root "packaging\取消文件关联.bat") $pkg
New-Item -ItemType Directory -Force (Join-Path $pkg "docs") | Out-Null
Copy-Item (Join-Path $root "docs\tianzheng-haochen.md") (Join-Path $pkg "docs")

$version = "v0.2"
$zip = Join-Path $distRoot "cadview-$version-win64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Get-ChildItem $pkg | Compress-Archive -DestinationPath $zip -CompressionLevel Optimal

$pkgBytes = (Get-ChildItem $pkg -Recurse -File | Measure-Object Length -Sum).Sum
$zipBytes = (Get-Item $zip).Length
Write-Host ""
Write-Host ("打包完成: " + $zip)
Write-Host ("  解压后体积: {0:N2} MB (判据 <= 35 MB)" -f ($pkgBytes / 1MB))
Write-Host ("  zip 体积:   {0:N2} MB (判据 <= 20 MB)" -f ($zipBytes / 1MB))
Write-Host ("  主程序:     {0:N2} MB" -f ((Get-Item (Join-Path $pkg "cadview.exe")).Length / 1MB))
Write-Host ("  侧车:       {0:N2} MB" -f ((Get-Item (Join-Path $pkg "gocad.exe")).Length / 1MB))
