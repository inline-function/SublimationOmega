# 实时编译进度视图 / live build view
#
# 用法 / Usage:
#   powershell -File tools/watch.ps1 target\mini2
#   powershell -File tools/watch.ps1 foundations --budget-ms 60000 --steps 2000000
#
# 这是一个"TUI v0"：消费 `check --progress` 的 `[progress]` 事件流。
# 证明阶段显示进度条：最大进度 = 动态估算的需要证明的命题数，
# 当前进度 = 已证明的命题数（失败数单独标红）。
# 事件格式是稳定的行协议，之后可以换成真正的 TUI/GUI（ratatui / web）。

param(
    [Parameter(Mandatory = $true)][string]$Path,
    [string]$Exe = "",
    [string]$BudgetMs = "",
    [string]$Steps = ""
)

$ErrorActionPreference = "Continue"
if ($Exe -eq "") {
    $Exe = Join-Path (Get-Location) "target\release\subl-frontend.exe"
}
if (-not (Test-Path $Exe)) {
    Write-Output "missing $Exe"
    exit 2
}

$argsList = @("check", $Path, "--progress")
if ($BudgetMs -ne "") { $argsList += @("--budget-ms", $BudgetMs) }
if ($Steps -ne "") { $argsList += @("--steps", $Steps) }

$current = ""
$done = 0
$failedObl = 0
$proofLine = ""
$start = Get-Date

function Render-Bar([int]$proved, [int]$estimate, [int]$failed, [int]$cached, [int]$width = 20) {
    if ($estimate -le 0) { $estimate = 1 }
    $filled = [Math]::Min($width, [Math]::Floor($width * $proved / $estimate))
    $bar = ("█" * $filled) + ("░" * ($width - $filled))
    $fail = if ($failed -gt 0) { " failed=$failed" } else { "" }
    return "proof [$bar] $proved/≈$estimate$fail cached=$cached"
}

& $Exe @argsList 2>&1 | ForEach-Object {
    $line = [string]$_
    if ($line -match '^\[progress\] (\S+)\t(.*)$') {
        $tag = $Matches[1]
        $detail = $Matches[2]
        switch ($tag) {
            "start" {
                Write-Host $detail -ForegroundColor DarkGray
            }
            "project" {
                Write-Host "project: $detail" -ForegroundColor Cyan
            }
            "fn" {
                $current = $detail
                Write-Host ("`r  … " + $current).PadRight(100) -NoNewline -ForegroundColor Yellow
            }
            "fn-done" {
                $done++
                $hasError = $detail -match 'errors=([1-9]\d*)'
                if ($hasError) {
                    Write-Host ("`r  ✗ " + $detail).PadRight(100) -ForegroundColor Red
                } else {
                    Write-Host ("`r  ✓ " + $detail).PadRight(100) -ForegroundColor Green
                }
                $current = ""
            }
            "obligation-start" {
                Write-Host ("`r  · " + $detail).PadRight(100) -NoNewline -ForegroundColor DarkGray
            }
            "obligation-done" {
                # detail: proved=N failed=K cached=C obligations=P/≈E functions=a/b
                if ($detail -match 'proved=(\d+) failed=(\d+) cached=(\d+) obligations=(\d+)/≈(\d+)') {
                    $proved = [int]$Matches[1]
                    $failed = [int]$Matches[2]
                    $cached = [int]$Matches[3]
                    $estimate = [int]$Matches[5]
                    $failedObl = $failed
                    $proofLine = Render-Bar $proved $estimate $failed $cached
                    $color = if ($failed -gt 0) { "Red" } else { "Cyan" }
                    Write-Host ("`r  " + $proofLine).PadRight(100) -NoNewline -ForegroundColor $color
                }
            }
            "obligation-fail" {
                Write-Host ("`r  ✗ " + $detail).PadRight(100) -ForegroundColor Red
            }
            default { }
        }
    }
    elseif ($line -match 'Error\[') {
        Write-Host $line -ForegroundColor Red
    }
    elseif ($line -match '^ok:') {
        Write-Host $line -ForegroundColor Green
    }
}

$elapsed = [math]::Round(((Get-Date) - $start).TotalSeconds, 1)
Write-Host ""
if ($proofLine -ne "") {
    Write-Host $proofLine -ForegroundColor Cyan
}
Write-Host "done: functions=$done failed-obligations=$failedObl elapsed=${elapsed}s" -ForegroundColor Cyan
if ($LASTEXITCODE -ne 0) { exit 1 }
