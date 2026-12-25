#requires -Version 7.0
[CmdletBinding()]
param(
    [string]$CliPath = '',
    [string]$OutputDir = 'work/p09-profile',
    [string]$DestinationRoot = 'work/p09-downloads',
    [switch]$UseWpr
)

$ErrorActionPreference = 'Stop'
$RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location $RepoRoot

function Read-ProfilerMetric([System.Diagnostics.Process]$Proc, [ref]$PeakRam, [ref]$PeakPrivate, [ref]$CpuMs, [ref]$UserMs, [ref]$KernelMs) {
    try {
        $Proc.Refresh()
        if ($Proc.PeakWorkingSet64 -gt $PeakRam.Value) { $PeakRam.Value = $Proc.PeakWorkingSet64 }
        if ($Proc.PrivateMemorySize64 -gt $PeakPrivate.Value) { $PeakPrivate.Value = $Proc.PrivateMemorySize64 }
        if ($Proc.TotalProcessorTime.TotalMilliseconds -gt $CpuMs.Value) { $CpuMs.Value = $Proc.TotalProcessorTime.TotalMilliseconds }
        if ($Proc.UserProcessorTime.TotalMilliseconds -gt $UserMs.Value) { $UserMs.Value = $Proc.UserProcessorTime.TotalMilliseconds }
        if ($Proc.PrivilegedProcessorTime.TotalMilliseconds -gt $KernelMs.Value) { $KernelMs.Value = $Proc.PrivilegedProcessorTime.TotalMilliseconds }
    }
    catch {
        if (-not $Proc.HasExited) { throw }
        Write-Verbose "Process exited during sampling: $($_.Exception.Message)"
    }
}

try {
    . ./scripts/environment.ps1
    $env:PATH = Get-DevPath

    $outFull = [IO.Path]::GetFullPath($OutputDir, $RepoRoot)
    $destFull = [IO.Path]::GetFullPath($DestinationRoot, $RepoRoot)
    [void][IO.Directory]::CreateDirectory($outFull)
    [void][IO.Directory]::CreateDirectory($destFull)

    $exe = if ([string]::IsNullOrWhiteSpace($CliPath)) {
        Join-Path $RepoRoot 'target\release\velocitydm-cli.exe'
    }
    else {
        [IO.Path]::GetFullPath($CliPath, $RepoRoot)
    }
    if (-not (Test-Path -LiteralPath $exe)) { throw "CLI binary not found: $exe" }

    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    $wprCaptured = $false
    $wprReason = 'not_requested'
    $etlPath = Join-Path $outFull 'velocitydm-profile.etl'

    if ($UseWpr) {
        if (-not $isAdmin) {
            $wprReason = 'requires_administrator'
            Write-Warning 'WPR/ETW capture requires an elevated PowerShell prompt. Recording tracing + process counter profile only.'
        }
        else {
            wpr -start GeneralProfile -start DiskIO -start FileIO -start Network
            if ($LASTEXITCODE -eq 0) {
                $wprCaptured = $true
                $wprReason = 'captured'
            }
            else {
                $wprReason = "wpr_start_failed_$LASTEXITCODE"
            }
        }
    }

    $serverPsi = [System.Diagnostics.ProcessStartInfo]::new((Get-Command node).Source)
    [void]$serverPsi.ArgumentList.Add((Join-Path $RepoRoot 'benchmarks\bench-server.mjs'))
    [void]$serverPsi.ArgumentList.Add('--control')
    $serverPsi.WorkingDirectory = $RepoRoot
    $serverPsi.UseShellExecute = $false
    $serverPsi.CreateNoWindow = $true
    $serverPsi.RedirectStandardOutput = $true
    $serverPsi.RedirectStandardError = $true

    $serverProc = [System.Diagnostics.Process]::Start($serverPsi)
    $serverErrTask = $serverProc.StandardError.ReadToEndAsync()
    $readyLine = $serverProc.StandardOutput.ReadLine()
    if ([string]::IsNullOrWhiteSpace($readyLine)) {
        throw "bench-server failed to start: $($serverErrTask.Result)"
    }
    $ready = ($readyLine | ConvertFrom-Json)
    $controlUrl = "http://127.0.0.1:$($ready.controlPort)"
    $token = [string]$ready.token
    $headers = @{ 'X-Bench-Token' = $token }

    $targets = @(
        @{ label = '100MB-http1'; mode = 'single'; timeout = 180; args = @('--workers', '1', '--fixed'); cfg = @{ sizeBytes = 100000000; protocol = 'http1'; filename = 'prof-100.bin' } },
        @{ label = '100MB-http1'; mode = 'static'; timeout = 180; args = @('--workers', '8', '--fixed'); cfg = @{ sizeBytes = 100000000; protocol = 'http1'; filename = 'prof-100.bin' } },
        @{ label = '1GB-http1'; mode = 'single'; timeout = 300; args = @('--workers', '1', '--fixed'); cfg = @{ sizeBytes = 1000000000; protocol = 'http1'; filename = 'prof-1G.bin' } },
        @{ label = '1GB-http1'; mode = 'static'; timeout = 300; args = @('--workers', '8', '--fixed'); cfg = @{ sizeBytes = 1000000000; protocol = 'http1'; filename = 'prof-1G.bin' } },
        @{ label = '1GB-http1'; mode = 'dynamic'; timeout = 300; args = @('--workers', '8', '--fixed', '--dynamic'); cfg = @{ sizeBytes = 1000000000; protocol = 'http1'; filename = 'prof-1G.bin' } },
        @{ label = '1GB-http1'; mode = 'adaptive'; timeout = 300; args = @('--workers', '8'); cfg = @{ sizeBytes = 1000000000; protocol = 'http1'; filename = 'prof-1G.bin' } },
        @{ label = '100MB-http2'; mode = 'single'; timeout = 180; args = @('--workers', '1', '--fixed'); cfg = @{ sizeBytes = 100000000; protocol = 'http2'; filename = 'prof-h2.bin' } },
        @{ label = '100MB-http2'; mode = 'static'; timeout = 180; args = @('--workers', '8', '--fixed'); cfg = @{ sizeBytes = 100000000; protocol = 'http2'; filename = 'prof-h2.bin' } }
    )

    $results = @()
    try {
        foreach ($t in $targets) {
            $body = $t.cfg | ConvertTo-Json -Compress
            $cfgResp = Invoke-RestMethod -Uri "$controlUrl/configure" -Method POST -Headers $headers -ContentType 'application/json' -Body $body -TimeoutSec 60
            $destPath = Join-Path $destFull ("prof-" + [guid]::NewGuid().ToString('N').Substring(0, 8) + ".bin")
            $psi = [System.Diagnostics.ProcessStartInfo]::new($exe)
            [void]$psi.ArgumentList.Add([string]$cfgResp.url)
            [void]$psi.ArgumentList.Add($destPath)
            foreach ($a in $t.args) { [void]$psi.ArgumentList.Add($a) }
            [void]$psi.ArgumentList.Add('--sha256')
            [void]$psi.ArgumentList.Add([string]$cfgResp.sha256)
            if ($cfgResp.caCertPath) {
                [void]$psi.ArgumentList.Add('--benchmark-ca')
                [void]$psi.ArgumentList.Add([string]$cfgResp.caCertPath)
            }
            $psi.WorkingDirectory = $RepoRoot
            $psi.UseShellExecute = $false
            $psi.CreateNoWindow = $true
            $psi.RedirectStandardOutput = $true
            $psi.RedirectStandardError = $true

            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $p = [System.Diagnostics.Process]::Start($psi)
            $outTask = $p.StandardOutput.ReadToEndAsync()
            $errTask = $p.StandardError.ReadToEndAsync()
            $peakRam = 0L
            $peakPrivate = 0L
            $cpuMs = 0.0
            $userMs = 0.0
            $kernelMs = 0.0
            try {
                while (-not $p.WaitForExit(5)) {
                    if ($sw.Elapsed.TotalSeconds -gt $t.timeout) {
                        try { $p.Kill($true) } catch { Write-Verbose "Kill after timeout: $($_.Exception.Message)" }
                        throw "Profile run $($t.label)/$($t.mode) timed out after $($t.timeout)s"
                    }
                    Read-ProfilerMetric -Proc $p -PeakRam ([ref]$peakRam) -PeakPrivate ([ref]$peakPrivate) -CpuMs ([ref]$cpuMs) -UserMs ([ref]$userMs) -KernelMs ([ref]$kernelMs)
                }
                $sw.Stop()
                Read-ProfilerMetric -Proc $p -PeakRam ([ref]$peakRam) -PeakPrivate ([ref]$peakPrivate) -CpuMs ([ref]$cpuMs) -UserMs ([ref]$userMs) -KernelMs ([ref]$kernelMs)
                $raw = $outTask.Result
                $errText = $errTask.Result
                if ($p.ExitCode -ne 0) {
                    throw "Profile run $($t.label)/$($t.mode) failed (exit $($p.ExitCode)): $($errText.Trim())"
                }
                $storage = $null
                $published = $null
                foreach ($line in ($raw -split "`r?`n")) {
                    if ([string]::IsNullOrWhiteSpace($line)) { continue }
                    try {
                        $obj = $line | ConvertFrom-Json
                        if ($obj.fields.message -eq 'storage') { $storage = $obj.fields }
                        elseif ($obj.fields.message -eq 'published') { $published = $obj.fields }
                    }
                    catch {
                        Write-Verbose "Skipping non-JSON profiler line: $($_.Exception.Message)"
                    }
                }
                if ($null -eq $storage -or $null -eq $published) {
                    throw "Profile run $($t.label)/$($t.mode) missing storage/published tracing event"
                }
                $elapsed = [Math]::Max([double]$storage.elapsed_ms, 0.001)
                $probe = [double]$storage.probe_ms
                $write = [double]$storage.write_ms
                $verify = [double]$storage.verify_ms
                $sync = [double]$storage.sync_ms
                $publish = [double]$storage.publish_ms
                $transferOnly = [Math]::Max(0.0, $elapsed - $probe - $verify - $sync - $publish)
                $entry = [ordered]@{
                    label = $t.label
                    mode = $t.mode
                    size_bytes = [int64]$cfgResp.sizeBytes
                    protocol = [string]$cfgResp.protocol
                    wall_ms = [Math]::Round($sw.Elapsed.TotalMilliseconds, 3)
                    engine_elapsed_ms = [Math]::Round($elapsed, 3)
                    probe_ms = [Math]::Round($probe, 3)
                    transfer_window_ms = [Math]::Round($transferOnly, 3)
                    writer_write_ms = [Math]::Round($write, 3)
                    verify_ms = [Math]::Round($verify, 3)
                    sync_ms = [Math]::Round($sync, 3)
                    publish_ms = [Math]::Round($publish, 3)
                    probe_pct = [Math]::Round(100.0 * $probe / $elapsed, 2)
                    transfer_window_pct = [Math]::Round(100.0 * $transferOnly / $elapsed, 2)
                    writer_write_pct = [Math]::Round(100.0 * $write / $elapsed, 2)
                    verify_pct = [Math]::Round(100.0 * $verify / $elapsed, 2)
                    sync_pct = [Math]::Round(100.0 * $sync / $elapsed, 2)
                    publish_pct = [Math]::Round(100.0 * $publish / $elapsed, 2)
                    cpu_ms = [Math]::Round($cpuMs, 2)
                    user_cpu_ms = [Math]::Round($userMs, 2)
                    kernel_cpu_ms = [Math]::Round($kernelMs, 2)
                    cpu_pct_total_cores = [Math]::Round(100.0 * $cpuMs / $sw.Elapsed.TotalMilliseconds / [Environment]::ProcessorCount, 3)
                    cpu_pct_single_core = [Math]::Round(100.0 * $cpuMs / $sw.Elapsed.TotalMilliseconds, 2)
                    peak_ram_mib = [Math]::Round($peakRam / 1048576.0, 2)
                    peak_private_mib = [Math]::Round($peakPrivate / 1048576.0, 2)
                    admission_wait_ms = [Math]::Round([double]$published.admission_wait_ms, 3)
                    first_byte_ms = [Math]::Round([double]$published.first_byte_ms, 3)
                    header_latency_ms = [Math]::Round([double]$published.header_latency_ms, 3)
                    queue_stalls = [int]$storage.queue_stalls
                    assembly_allocations = [int]$storage.assembly_allocations
                    copied_mib = [Math]::Round([double]$storage.copied_bytes / 1048576.0, 2)
                    http1 = [int]$published.http1
                    http2 = [int]$published.http2
                }
                $results += [pscustomobject]$entry
                Write-Output ("  {0} {1}: elapsed={2}ms transfer={3}% (write={4}%) verify={5}% sync={6}% cpu1core={7}% ram={8}MiB" -f $entry.label, $entry.mode, $entry.engine_elapsed_ms, $entry.transfer_window_pct, $entry.writer_write_pct, $entry.verify_pct, $entry.sync_pct, $entry.cpu_pct_single_core, $entry.peak_ram_mib)
            }
            finally {
                try { if (-not $p.HasExited) { $p.Kill($true) } } catch { Write-Verbose "Final kill: $($_.Exception.Message)" }
                $p.Dispose()
                if (Test-Path -LiteralPath $destPath) { Remove-Item -LiteralPath $destPath -Force -ErrorAction SilentlyContinue }
            }
        }
    }
    finally {
        try {
            $null = Invoke-RestMethod -Uri "$controlUrl/shutdown" -Method POST -Headers $headers -TimeoutSec 10
        }
        catch {
            Write-Verbose "Server shutdown request skipped: $($_.Exception.Message)"
        }
        if ($null -ne $serverProc) {
            try {
                if (-not $serverProc.WaitForExit(3000)) { $serverProc.Kill($true) }
            }
            catch {
                Write-Verbose "Server process termination skipped: $($_.Exception.Message)"
            }
            $serverProc.Dispose()
        }
        if ($wprCaptured) {
            wpr -stop $etlPath
        }
    }

    $report = [ordered]@{
        utc = [datetime]::UtcNow.ToString('o')
        is_admin = $isAdmin
        wpr_captured = $wprCaptured
        wpr_reason = $wprReason
        wpr_etl_path = if ($wprCaptured) { $etlPath } else { $null }
        wpr_manual_command = 'pwsh -NoProfile -File benchmarks/profile-windows.ps1 -UseWpr (run in elevated Administrator shell)'
        cli_path = $exe
        profiles = $results
    }
    $reportPath = Join-Path $outFull 'profile-report.json'
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $reportPath -Encoding utf8NoBOM
    Write-Output "Wrote $reportPath"
}
finally {
    Pop-Location
}
