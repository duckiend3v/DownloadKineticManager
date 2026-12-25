#requires -Version 7.2
param([long[]]$Sizes = @(8MB, 128MB, 1GB, (4GB + 1)), [int]$LimitMiB = 32)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$target = $env:CARGO_TARGET_DIR ?? (Join-Path $root 'target')
$cli = (Resolve-Path "$target/release/velocitydm-cli.exe").Path
$server = [Diagnostics.Process]::new()
$server.StartInfo.FileName = (Get-Command node.exe).Source
$server.StartInfo.ArgumentList.Add((Join-Path $PSScriptRoot 'fixture.mjs'))
$server.StartInfo.UseShellExecute = $false
$server.StartInfo.RedirectStandardOutput = $true
$server.StartInfo.CreateNoWindow = $true
$block = [byte[]]::new(1MB)
[Array]::Fill[byte]($block, 0x5a)
$directory = New-Item -ItemType Directory -Path (Join-Path $root "work/memory-$([guid]::NewGuid())") -Force
$peaks = @()
try {
    if (!$server.Start()) { throw 'Cannot start fixture' }
    $port = [int]$server.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(15)).Result
    if ($port -lt 1) { throw 'Invalid fixture port' }
    foreach ($size in $Sizes) {
        $file = Join-Path $directory.FullName "$size.bin"
        $hash = [Security.Cryptography.IncrementalHash]::CreateHash('SHA256')
        try {
            for ($left = $size; $left -gt 0; $left -= $block.Length) {
                $hash.AppendData($block, 0, [int][Math]::Min($left, [long]$block.Length))
            }
            $expected = [Convert]::ToHexString($hash.GetHashAndReset())
        }
        finally { $hash.Dispose() }
        $process = [Diagnostics.Process]::new()
        $process.StartInfo.FileName = $cli
        foreach ($arg in @("http://127.0.0.1:$port/$size", $file, '--sha256', $expected)) {
            $process.StartInfo.ArgumentList.Add($arg)
        }
        $process.StartInfo.UseShellExecute = $false
        $process.StartInfo.RedirectStandardOutput = $true
        $process.StartInfo.CreateNoWindow = $true
        if (!$process.Start()) { throw 'Cannot start CLI' }
        try {
            $log = $process.StandardOutput.ReadToEndAsync()
            $peak = 0L
            $timer = [Diagnostics.Stopwatch]::StartNew()
            while (!$process.WaitForExit(2)) {
                if ($timer.Elapsed.TotalMinutes -gt 10) { throw 'Transfer deadline exceeded' }
                $process.Refresh()
                try { $peak = [Math]::Max($peak, $process.PeakWorkingSet64) }
                catch { if (!$process.HasExited) { throw } }
            }
            $lines = $log.Result.Trim() -split '\r?\n'
            if ($process.ExitCode -or !$peak) { throw "CLI or peak sampling failed: $($lines[-1])" }
            $published = ($lines[-1] | ConvertFrom-Json).fields
            $progress = ($lines[-2] | ConvertFrom-Json).fields
            if ($published.written -ne $size -or $published.sha256 -ne $expected -or
                $progress.total -ne $size -or $progress.written -ne $size -or
                (Get-Item -LiteralPath $file).Length -ne $size -or
                (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw 'Integrity or progress mismatch' }
            $peaks += $peak
            "PASS bytes=$size peak_working_set_bytes=$peak sha256=$expected"
            Remove-Item -LiteralPath $file
        }
        finally {
            if (!$process.HasExited) { $process.Kill() }
            $process.Dispose()
        }
    }
    $delta = ($peaks | Measure-Object -Maximum).Maximum - $peaks[0]
    if ($delta -ge $LimitMiB * 1MB) { throw "Peak growth exceeded threshold: $delta" }
    "PASS peak_growth_bytes=$delta limit_mib=$LimitMiB"
}
finally {
    if (!$server.HasExited) { $server.Kill() }
    $server.Dispose()
    # Preserve failed trials for diagnosis and remove successful empty directories.
    if (!$directory.GetFileSystemInfos().Count) { $directory.Delete() }
}
