#requires -Version 7.0
[CmdletBinding()]
param(
    [switch]$Large,
    [ValidateRange(1, 20)][int]$Rounds = 5,
    [string]$OutputFile = 'work/disk.jsonl'
)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $build = cargo test --locked --lib --release -p download-engine --no-run --message-format=json
    if ($LASTEXITCODE) { throw 'Benchmark build failed' }
    $exe = ($build | ConvertFrom-Json | Where-Object executable).executable
    $cases = @('serial', 'multi', 'slow', 'normal', 'fresh', 'reserve', 'bypass', 'direct', 'queued')
    if ($Large) { $cases = @('large') }
    $matrix = foreach ($case in $cases) {
        $sizes = if ($case -in 'serial', 'multi', 'slow', 'normal') { 64, 128, 256, 512, 1024 } else { 256 }
        foreach ($kib in $sizes) { [pscustomobject]@{ mode = $case; kib = $kib } }
    }
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent ([IO.Path]::GetFullPath($OutputFile, (Get-Location).Path))))
    if (Test-Path -LiteralPath $OutputFile) { throw 'Choose a new result path' }
    $root = (Get-Location).Path
    for ($round = 0; $round -le $Rounds; $round++) {
        for ($i = 0; $i -lt $matrix.Count; $i++) {
            $index = ($i + 7 * $round) % $matrix.Count
            if ($round % 2) { $index = $matrix.Count - 1 - $index }
            $item = $matrix[$index]
            $spec = [Diagnostics.ProcessStartInfo]::new($exe, '--ignored --exact disk_bench::sample --nocapture')
            $spec.WorkingDirectory = $root
            $spec.UseShellExecute = $false
            $spec.CreateNoWindow = $true
            $spec.RedirectStandardOutput = $true
            $spec.Environment['VDM_CASE'] = $item.mode
            $spec.Environment['VDM_KIB'] = $item.kib
            $p = [Diagnostics.Process]::Start($spec)
            try {
                $deadline = [Diagnostics.Stopwatch]::StartNew()
                $peak = 0L
                $cpu = 0.0
                $outputTask = $p.StandardOutput.ReadToEndAsync()
                while (!$p.WaitForExit(5)) {
                    if ($deadline.Elapsed.TotalSeconds -gt 120) {
                        throw "Timed out waiting for $item"
                    }
                    $p.Refresh()
                    try {
                        $peak = [Math]::Max($peak, $p.PeakWorkingSet64)
                        $cpu = [Math]::Max($cpu, $p.TotalProcessorTime.TotalMilliseconds)
                    }
                    catch { if (!$p.HasExited) { throw } }
                }
                $raw = $outputTask.Result
                if ($peak -le 0) { throw "Resource counters missing for $item" }
                if ($p.ExitCode -or $raw -notmatch '(?m)^SAMPLE (.+)$') { throw "$item failed $raw" }
                $row = $Matches[1] | ConvertFrom-Json -AsHashtable
                $row.rounds = $Rounds
                $row.round = $round
                $row.utc = [datetime]::UtcNow.ToString('o')
                $row.mode = $item.mode
                $row.kib = $item.kib
                $row.peak_bytes = $peak
                $row.cpu_ms = $cpu
                $row.process_ms = ($p.ExitTime - $p.StartTime).TotalMilliseconds
                $row.cpu_pct = 100 * $cpu / $row.process_ms / [Environment]::ProcessorCount
                $row | ConvertTo-Json -Compress | Add-Content -LiteralPath $OutputFile
            }
            finally {
                try {
                    if (!$p.HasExited) { $p.Kill() }
                }
                finally { $p.Dispose() }
            }
        }
        Write-Output "Finished round $round"
    }
}
finally { Pop-Location }
