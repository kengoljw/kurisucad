param(
    [string]$Exe = "target/release/kurisucad.exe",
    [string]$Fixture = "target/large_scene.ndjson",
    [string]$Report = "target/bench-large.json",
    [double]$MaxFirstMs = 2000,
    [double]$MaxDragMs = 16,
    [int]$DragFrames = 40
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Test-Path $Exe)) {
    Write-Host "未找到 $Exe，先构建 release 主程序…"
    cargo build --release -p kurisucad-app --bin kurisucad
    if ($LASTEXITCODE -ne 0) { exit 1 }
}

if (-not (Test-Path $Fixture)) {
    Write-Host "生成大图夹具 $Fixture …"
    cargo run --release -p kurisucad-scene --example gen_large_scene -- $Fixture
    if ($LASTEXITCODE -ne 0) { exit 1 }
}

Remove-Item -Force -ErrorAction SilentlyContinue $Report

$env:KURISU_BENCH = $Report
$env:KURISU_BENCH_FRAMES = "$DragFrames"
$env:KURISU_BENCH_MAX_FIRST_MS = "$MaxFirstMs"
$env:KURISU_BENCH_MAX_DRAG_MS = "$MaxDragMs"

$p = Start-Process -FilePath $Exe -ArgumentList @($Fixture) -PassThru -Wait
$code = $p.ExitCode

Remove-Item Env:KURISU_BENCH -ErrorAction SilentlyContinue
Remove-Item Env:KURISU_BENCH_FRAMES -ErrorAction SilentlyContinue
Remove-Item Env:KURISU_BENCH_MAX_FIRST_MS -ErrorAction SilentlyContinue
Remove-Item Env:KURISU_BENCH_MAX_DRAG_MS -ErrorAction SilentlyContinue

if (-not (Test-Path $Report)) {
    Write-Host "[FAIL] 验收报告未生成（退出码 $code）"
    exit 1
}

$r = Get-Content $Report -Raw | ConvertFrom-Json
Write-Host ("大图验收：实体 {0}（折线 {1} / 文字 {2}）" -f $r.entities, $r.flat_polylines, $r.flat_texts)
Write-Host ("  首帧 {0:N2} ms（阈值 < {1} ms）" -f $r.first_frame_ms, $r.thresholds.first_frame_ms)
Write-Host ("  拖动帧 平均 {0:N2} ms / P95 {1:N2} ms / 最大 {2:N2} ms（阈值 < {3} ms）" -f $r.drag_avg_ms, $r.drag_p95_ms, $r.drag_max_ms, $r.thresholds.drag_frame_ms)

if ($code -ne 0 -or -not $r.pass) {
    Write-Host "[FAIL] 大图不冻结验收未通过（退出码 $code，报告 $Report）"
    exit 1
}
Write-Host "[OK] 大图不冻结验收通过（报告 $Report）"
exit 0
