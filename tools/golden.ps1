# 证明回归语料 / Proof golden corpus
#
# 用法 / Usage:
#   powershell -File tools/golden.ps1            # 跑全部并打印摘要
#   powershell -File tools/golden.ps1 -Out base.txt
#
# 纯增强的判据 / What "pure enhancement" means here:
#   * 每个工程的 exit code 不下降
#   * 每个工程的错误数不增加
#   * 按文件归因的错误数不增加（避免"总数不变但错误搬了家"）

param(
    [string]$Out = "",
    [switch]$KeepCache,
    [switch]$Slow,
    [string]$Exe = ""
)

$ErrorActionPreference = "Continue"
if ($Exe -eq "") { $Exe = Join-Path (Get-Location) "target\release\subl-frontend.exe" }
$exe = $Exe
if (-not (Test-Path $exe)) {
    Write-Output "missing $exe (run: cargo build --release -p subl-frontend)"
    exit 2
}

$projects = @(
    "target\real1",      # foundations/set/common.subl（14 定理）
    "target\mini2",      # lemmas + common + recur（截断）
    "target\filter8",    # lambda 进命题
    "target\filter9",    # 命题内调用 + 具名谓词
    "target\filter10",   # ∈ + filter + ≠ 端到端
    "target\inok",       # ∈（List）/ ¬<p>
    "target\inprobe",    # ∈（Set）
    "target\comp1",      # 伴生等价
    "target\opprobe2",   # ≠ ↔ ¬(=)
    "target\ang1",       # 角度写法
    "target\lib2",       # 9 条定理（角度）
    "target\reflect2",   # Bool 反射：!= / if / ! → 命题
    "target\sprobe"      # 假命题门禁：必须失败
)

if ($Slow) { $projects = @("target\mini3") + $projects }
if (-not $KeepCache) {
    Remove-Item "target\.subl-proof-cache" -ErrorAction SilentlyContinue
}

$lines = @()
$failures = 0
foreach ($project in $projects) {
    if (-not (Test-Path $project)) {
        $lines += "$project`tMISSING`t-`t-"
        $failures++
        continue
    }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $raw = (& $exe check $project 2>&1 | Out-String)
    $code = $LASTEXITCODE
    $sw.Stop()
    $projectOutput = $raw -split "`r?`n"
    $errors = ($projectOutput | Select-String -Pattern "Error\[").Count
    $files = @{}
    $current = ""
    foreach ($line in $projectOutput) {
        if ($line -match "Error\[(E-[A-Z-]+)\]") { $current = $Matches[1] }
        elseif ($line -match "([\w/\\-]+\.subl):(\d+):") {
            $f = $Matches[1]
            if (-not $files.ContainsKey($f)) { $files[$f] = 0 }
            $files[$f]++
        }
    }
    $attrib = ($files.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ","
    $lines += "$project`texit=$code`terrors=$errors`tms=$($sw.ElapsedMilliseconds)`t$attrib"
}

$lines | ForEach-Object { Write-Output $_ }
if ($Out -ne "") { [System.IO.File]::WriteAllLines($Out, [string[]]$lines, [System.Text.UTF8Encoding]::new($false)) }
Write-Output "---"
Write-Output "projects=$($projects.Count) missing_or_failed=$failures"