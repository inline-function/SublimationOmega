$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$examples = Join-Path $root 'examples'
$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("subl-examples-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tempRoot | Out-Null
$fail = 0
try {
    $mains = Get-ChildItem -Path $examples -Recurse -Filter main.subl | Sort-Object FullName
    foreach ($main in $mains) {
        $dir = Split-Path -Parent $main.FullName
        $name = Resolve-Path -Relative $dir
        $work = Join-Path $tempRoot ([guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force $work | Out-Null
        $sir = Join-Path $work 'demo.sir'
        $dist = Join-Path $work 'dist'
        try {
            if (Test-Path (Join-Path $dir '.settings')) {
                & cargo run --quiet --manifest-path (Join-Path $root 'Cargo.toml') -p subl-frontend -- check $dir | Out-Null
                if ($LASTEXITCODE -ne 0) { throw 'compile failed' }
                & cargo run --quiet --manifest-path (Join-Path $root 'Cargo.toml') -p subl-frontend -- emit $dir -o $sir | Out-Null
            } else {
                & cargo run --quiet --manifest-path (Join-Path $root 'Cargo.toml') -p subl-frontend -- check $main.FullName | Out-Null
                if ($LASTEXITCODE -ne 0) { throw 'compile failed' }
                & cargo run --quiet --manifest-path (Join-Path $root 'Cargo.toml') -p subl-frontend -- emit $main.FullName -o $sir | Out-Null
            }
            if ($LASTEXITCODE -ne 0) { throw 'emit failed' }
            & cargo run --quiet --manifest-path (Join-Path $root 'Cargo.toml') -p subl-backend-js -- build $sir -o $dist | Out-Null
            if ($LASTEXITCODE -ne 0) { throw 'build failed' }
            Push-Location $dist
            try {
                $actual = (& node (Join-Path $dist 'main.mjs')) -join "`n"
            } finally {
                Pop-Location
            }
            $expectedPath = Join-Path $dir 'expected.txt'
            $expected = if (Test-Path $expectedPath) { Get-Content $expectedPath -Raw } else { '' }
            if ($actual.TrimEnd() -ne $expected.TrimEnd()) {
                Write-Host "FAIL $name"
                Write-Host "  expected: $($expected.TrimEnd())"
                Write-Host "  actual:   $($actual.TrimEnd())"
                $fail++
            } else {
                Write-Host "PASS $name"
            }
        } catch {
            Write-Host "FAIL $name : $_"
            $fail++
        } finally {
            Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
        }
    }
} finally {
    Remove-Item -Recurse -Force $tempRoot -ErrorAction SilentlyContinue
}
if ($fail -gt 0) {
    Write-Host "$fail example(s) failed"
    exit 1
}
Write-Host 'all examples passed'