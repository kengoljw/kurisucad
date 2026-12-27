# 打包 kurisucad 绿色版：构建 release + 侧车，组装 dist\kurisucad\ 并打 zip。
# 用法：powershell -ExecutionPolicy Bypass -File scripts\package.ps1 [-SkipBuild]
param([switch]$SkipBuild)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $SkipBuild) {
    Write-Host "==> 构建侧车 kurisuengine.exe（纯静态）"
    Push-Location (Join-Path $root "vendor-engine")
    $env:CGO_ENABLED = "0"
    $env:GOOS = "windows"
    $env:GOARCH = "amd64"
    & go build -trimpath -ldflags "-s -w" -o ../kurisuengine.exe ./cmd/cadscene/
    if ($LASTEXITCODE -ne 0) { throw "go build failed" }
    Pop-Location

    Write-Host "==> 构建主程序 kurisucad.exe（release，静态 CRT）"
    & cargo build --release -p kurisucad-app --bin kurisucad
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Write-Host "==> 构建验证 CLI kurisucli.exe（release）"
    & cargo build --release -p kurisucad-cli --bin kurisucli
    if ($LASTEXITCODE -ne 0) { throw "cargo build kurisucli failed" }
}

$distRoot = Join-Path $root "dist"
$pkg = Join-Path $distRoot "kurisucad"
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
New-Item -ItemType Directory -Force $pkg | Out-Null
New-Item -ItemType Directory -Force (Join-Path $pkg "LICENSES") | Out-Null

Copy-Item (Join-Path $root "target\release\kurisucad.exe") $pkg
Copy-Item (Join-Path $root "kurisuengine.exe") $pkg
Copy-Item (Join-Path $root "engine.json") $pkg
Copy-Item (Join-Path $root "assets\icon.ico") $pkg
# 打包时把侧车 kurisuengine.exe 的 SHA-256 注入 dist 的 engine.json（运行前校验文件完整性）
$hash = (Get-FileHash (Join-Path $pkg "kurisuengine.exe") -Algorithm SHA256).Hash.ToLower()
$ej = Join-Path $pkg "engine.json"
$ejObj = Get-Content $ej -Raw | ConvertFrom-Json
$ejObj | Add-Member -NotePropertyName sha256 -NotePropertyValue $hash -Force
$ejObj | ConvertTo-Json | Set-Content $ej -Encoding ascii
Copy-Item (Join-Path $root "vendor-engine\LICENSE") (Join-Path $pkg "LICENSES\Apache-2.0-go-cad.txt")
Get-ChildItem (Join-Path $root "packaging\LICENSES") -File | ForEach-Object { Copy-Item $_.FullName (Join-Path $pkg "LICENSES") }
Copy-Item (Join-Path $root "packaging\THIRD_PARTY_NOTICES.txt") $pkg
Copy-Item (Join-Path $root "packaging\使用说明.txt") $pkg
Copy-Item (Join-Path $root "packaging\注册文件关联.bat") $pkg
Copy-Item (Join-Path $root "packaging\取消文件关联.bat") $pkg
New-Item -ItemType Directory -Force (Join-Path $pkg "docs") | Out-Null
Copy-Item (Join-Path $root "docs\tianzheng-haochen.md") (Join-Path $pkg "docs")

# 打包冒烟：把 kurisucli 临时放进 dist 包目录，用包内 kurisuengine.exe + engine.json 跑一张样本图
$cliSrc = Join-Path $root "target\release\kurisucli.exe"
if (-not (Test-Path $cliSrc)) { throw "缺少 target\release\kurisucli.exe，请完整构建（不要用 -SkipBuild 跳过）" }
$cliTmp = Join-Path $pkg "kurisucli.exe"
Copy-Item $cliSrc $cliTmp
Write-Host "==> 打包冒烟：kurisucli verify arc_2004.dwg"
& $cliTmp verify (Join-Path $root "vendor-engine\testdata\arc_2004.dwg") --timeout 60 | Out-Null
$smokeCode = $LASTEXITCODE
Remove-Item $cliTmp -Force
if ($smokeCode -ne 0) { throw "打包冒烟失败：kurisucli verify 退出码 $smokeCode" }

$verLine = Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "([^"]+)"' | Select-Object -First 1
$version = "v" + $verLine.Matches[0].Groups[1].Value
$zip = Join-Path $distRoot "kurisucad-$version-win64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Get-ChildItem $pkg | Compress-Archive -DestinationPath $zip -CompressionLevel Optimal

$pkgBytes = (Get-ChildItem $pkg -Recurse -File | Measure-Object Length -Sum).Sum
$zipBytes = (Get-Item $zip).Length
Write-Host ""
Write-Host ("打包完成: " + $zip)
Write-Host ("  解压后体积: {0:N2} MB (判据 <= 35 MB)" -f ($pkgBytes / 1MB))
Write-Host ("  zip 体积:   {0:N2} MB (判据 <= 20 MB)" -f ($zipBytes / 1MB))
Write-Host ("  主程序:     {0:N2} MB" -f ((Get-Item (Join-Path $pkg "kurisucad.exe")).Length / 1MB))
Write-Host ("  侧车:       {0:N2} MB" -f ((Get-Item (Join-Path $pkg "kurisuengine.exe")).Length / 1MB))

# 体积断言：超限直接失败，避免误把调试符号或字体打包进去
if ($pkgBytes -gt 35MB) { throw ("解压后体积超过 35 MB 判据：{0:N2} MB" -f ($pkgBytes / 1MB)) }
if ($zipBytes -gt 20MB) { throw ("zip 体积超过 20 MB 判据：{0:N2} MB" -f ($zipBytes / 1MB)) }
