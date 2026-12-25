#requires -Version 7.0
[CmdletBinding()]
param(
    [ValidateSet('sizes', 'profiles', 'all', 'quick')][string]$Suite = 'all',
    [string[]]$Sizes = @('10MB', '100MB', '1GB', '5GB', '10GB'),
    [string[]]$Modes = @('single', 'static', 'dynamic', 'adaptive'),
    [ValidateRange(1, 20)][int]$Rounds = 3,
    [ValidateRange(1, 10)][int]$LargeRounds = 2,
    [string]$CliPath = '',
    [string]$CompareBaseline = '',
    [string]$OutputDir = 'work/p09-run',
    [string]$DestinationRoot = 'work/p09-downloads',
    [switch]$SkipBuild,
    [switch]$SkipWarmup
)

$ErrorActionPreference = 'Stop'
$RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location $RepoRoot

function ConvertTo-SizeByte([string]$Label) {
    switch ($Label.ToUpperInvariant()) {
        '10MB' { return 10000000L }
        '16MB' { return 16000000L }
        '100MB' { return 100000000L }
        '1GB' { return 1000000000L }
        '5GB' { return 5000000000L }
        '10GB' { return 10000000000L }
        default { throw "Unsupported size label: $Label" }
    }
}

function Get-StreamingSha256([string]$Path) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $buffer = [byte[]]::new(1048576)
    $stream = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::Read)
    try {
        while (($read = $stream.Read($buffer, 0, $buffer.Length)) -gt 0) {
            [void]$sha.TransformBlock($buffer, 0, $read, $buffer, 0)
        }
        [void]$sha.TransformFinalBlock([byte[]]::new(0), 0, 0)
        return ([System.BitConverter]::ToString($sha.Hash).Replace('-', '').ToLowerInvariant())
    }
    finally {
        $stream.Dispose()
        $sha.Dispose()
    }
}

function Invoke-BenchApi([string]$BaseUrl, [string]$Token, [string]$Method, [string]$Path, $Body = $null) {
    $headers = @{ 'X-Bench-Token' = $Token }
    if ($null -ne $Body) {
        $json = $Body | ConvertTo-Json -Depth 5 -Compress
        return Invoke-RestMethod -Uri ($BaseUrl + $Path) -Method $Method -Headers $headers -ContentType 'application/json' -Body $json -TimeoutSec 120
    }
    return Invoke-RestMethod -Uri ($BaseUrl + $Path) -Method $Method -Headers $headers -TimeoutSec 60
}

function Get-ModeCliArgument([string]$Mode, [int]$Retries) {
    switch ($Mode) {
        'single' { return @('--workers', '1', '--fixed', '--retries', [string]$Retries) }
        'static' { return @('--workers', '8', '--fixed', '--retries', [string]$Retries) }
        'dynamic' { return @('--workers', '8', '--fixed', '--dynamic', '--retries', [string]$Retries) }
        'adaptive' { return @('--workers', '8', '--retries', [string]$Retries) }
        default { throw "Unknown mode: $Mode" }
    }
}

function Get-DiskModelForDrive([string]$DriveLetter) {
    try {
        $partition = Get-Partition -DriveLetter $DriveLetter -ErrorAction Stop
        $disk = $partition | Get-Disk -ErrorAction Stop
        if ($disk -and $disk.FriendlyName) {
            return [string]$disk.FriendlyName
        }
    }
    catch {
        Write-Verbose "Get-Partition/Get-Disk unavailable for ${DriveLetter}: $($_.Exception.Message)"
    }
    $fallback = Get-CimInstance Win32_DiskDrive | Select-Object -First 1
    if ($fallback) { return [string]$fallback.Model }
    return 'unknown'
}

function Read-ProcessMetric([System.Diagnostics.Process]$Proc, [ref]$PeakRam, [ref]$PeakPrivate, [ref]$CpuMs, [ref]$UserCpuMs, [ref]$KernelCpuMs) {
    try {
        $Proc.Refresh()
        if ($Proc.PeakWorkingSet64 -gt $PeakRam.Value) { $PeakRam.Value = $Proc.PeakWorkingSet64 }
        if ($Proc.PrivateMemorySize64 -gt $PeakPrivate.Value) { $PeakPrivate.Value = $Proc.PrivateMemorySize64 }
        $curCpu = $Proc.TotalProcessorTime.TotalMilliseconds
        if ($curCpu -gt $CpuMs.Value) { $CpuMs.Value = $curCpu }
        $curUser = $Proc.UserProcessorTime.TotalMilliseconds
        if ($curUser -gt $UserCpuMs.Value) { $UserCpuMs.Value = $curUser }
        $curKernel = $Proc.PrivilegedProcessorTime.TotalMilliseconds
        if ($curKernel -gt $KernelCpuMs.Value) { $KernelCpuMs.Value = $curKernel }
    }
    catch {
        if (-not $Proc.HasExited) { throw }
        Write-Verbose "Process exited while sampling counters: $($_.Exception.Message)"
    }
}

function Invoke-SingleTrial {
    param(
        [string]$ExePath,
        [string]$Variant,
        [string]$BaseUrl,
        [string]$Token,
        [string]$Scenario,
        [hashtable]$ServerConfig,
        [string]$Mode,
        [int]$Round,
        [int]$OrderIndex,
        [int]$Retries,
        [string]$DestDir,
        [int]$TimeoutSeconds
    )
    $configured = Invoke-BenchApi -BaseUrl $BaseUrl -Token $Token -Method 'POST' -Path '/configure' -Body $ServerConfig
    $sizeBytes = [int64]$configured.sizeBytes
    $expectedSha = [string]$configured.sha256
    $fileName = "vdm-${Scenario}-${Variant}-${Mode}-r${Round}-o${OrderIndex}-$([guid]::NewGuid().ToString('N').Substring(0,8)).bin"
    $destPath = Join-Path $DestDir $fileName

    $argsList = [System.Collections.Generic.List[string]]::new()
    $argsList.Add([string]$configured.url)
    $argsList.Add($destPath)
    foreach ($a in (Get-ModeCliArgument -Mode $Mode -Retries $Retries)) { $argsList.Add($a) }
    $argsList.Add('--sha256')
    $argsList.Add($expectedSha)
    if ($configured.caCertPath) {
        $argsList.Add('--benchmark-ca')
        $argsList.Add([string]$configured.caCertPath)
    }

    $psi = [System.Diagnostics.ProcessStartInfo]::new($ExePath)
    foreach ($a in $argsList) { [void]$psi.ArgumentList.Add($a) }
    $psi.WorkingDirectory = $RepoRoot
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true

    $record = [ordered]@{
        utc = [datetime]::UtcNow.ToString('o')
        variant = $Variant
        scenario = $Scenario
        protocol = [string]$configured.protocol
        size_bytes = $sizeBytes
        mode = $Mode
        round = $Round
        order_index = $OrderIndex
        status = 'failed'
        verified = $false
        sha256_expected = $expectedSha
        sha256_actual = ''
        error = $null
    }

    $proc = $null
    $sw = [System.Diagnostics.Stopwatch]::new()
    $peakRam = 0L
    $peakPrivate = 0L
    $cpuMs = 0.0
    $userCpuMs = 0.0
    $kernelCpuMs = 0.0
    try {
        $sw.Start()
        $proc = [System.Diagnostics.Process]::Start($psi)
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        while (-not $proc.WaitForExit(5)) {
            if ($sw.Elapsed.TotalSeconds -gt $TimeoutSeconds) {
                try { $proc.Kill($true) } catch { Write-Verbose "Kill after timeout: $($_.Exception.Message)" }
                throw "timeout after ${TimeoutSeconds}s"
            }
            Read-ProcessMetric -Proc $proc -PeakRam ([ref]$peakRam) -PeakPrivate ([ref]$peakPrivate) -CpuMs ([ref]$cpuMs) -UserCpuMs ([ref]$userCpuMs) -KernelCpuMs ([ref]$kernelCpuMs)
        }
        $sw.Stop()
        $totalMs = $sw.Elapsed.TotalMilliseconds
        Read-ProcessMetric -Proc $proc -PeakRam ([ref]$peakRam) -PeakPrivate ([ref]$peakPrivate) -CpuMs ([ref]$cpuMs) -UserCpuMs ([ref]$userCpuMs) -KernelCpuMs ([ref]$kernelCpuMs)

        $stdoutText = $outTask.Result
        $stderrText = $errTask.Result
        $serverStats = Invoke-BenchApi -BaseUrl $BaseUrl -Token $Token -Method 'GET' -Path '/stats'

        if ($proc.ExitCode -ne 0) {
            throw "exit $($proc.ExitCode): $($stderrText.Trim()) $($stdoutText.Trim().Split("`n")[-1])"
        }
        if ($peakRam -le 0) {
            throw 'process peak working set counter was zero'
        }

        $storage = $null
        $published = $null
        $peakProgressMbps = 0.0
        foreach ($line in ($stdoutText -split "`r?`n")) {
            if ([string]::IsNullOrWhiteSpace($line)) { continue }
            try {
                $obj = $line | ConvertFrom-Json
                if ($obj.fields.message -eq 'storage') { $storage = $obj.fields }
                elseif ($obj.fields.message -eq 'published') { $published = $obj.fields }
                elseif ($obj.fields.message -eq 'progress' -and $null -ne $obj.fields.bytes_per_second) {
                    $mbps = [double]$obj.fields.bytes_per_second / 1000000.0
                    if ($mbps -gt $peakProgressMbps) { $peakProgressMbps = $mbps }
                }
            }
            catch {
                Write-Verbose "Skipping non-JSON stdout line: $($_.Exception.Message)"
            }
        }
        if ($null -eq $storage -or $null -eq $published) {
            throw 'missing storage or published tracing event'
        }
        if ([int64]$published.written -ne $sizeBytes) {
            throw "written mismatch: $($published.written) != $sizeBytes"
        }
        if ([string]$published.sha256 -ne $expectedSha) {
            throw "engine sha256 mismatch: $($published.sha256) != $expectedSha"
        }
        if (-not (Test-Path -LiteralPath $destPath)) {
            throw 'published destination file missing'
        }
        $actualLen = (Get-Item -LiteralPath $destPath).Length
        if ($actualLen -ne $sizeBytes) {
            throw "file length mismatch: $actualLen != $sizeBytes"
        }
        $actualSha = Get-StreamingSha256 -Path $destPath
        if ($actualSha -ne $expectedSha) {
            throw "independent sha256 mismatch: $actualSha != $expectedSha"
        }
        if ($configured.protocol -eq 'http2' -and [int]$published.http2 -le 0) {
            throw "expected HTTP/2 responses > 0, got $($published.http2)"
        }

        $procMs = [Math]::Max($totalMs, ($proc.ExitTime - $proc.StartTime).TotalMilliseconds)
        $cpuPct = if ($procMs -gt 0) { 100.0 * $cpuMs / $procMs / [Environment]::ProcessorCount } else { 0.0 }
        $writeMs = [double]$storage.write_ms
        $diskWriteMbps = if ($writeMs -gt 0) { ($sizeBytes / 1000000.0) / ($writeMs / 1000.0) } else { 0.0 }
        $avgMbps = ($sizeBytes / 1000000.0) / ($totalMs / 1000.0)
        $peakWriteMbps = [double]$storage.peak_write_bps / 1000000.0

        $record.status = 'ok'
        $record.verified = $true
        $record.sha256_actual = $actualSha
        $record.total_time_ms = [Math]::Round($totalMs, 3)
        $record.engine_elapsed_ms = [Math]::Round([double]$storage.elapsed_ms, 3)
        $record.avg_throughput_mbps = [Math]::Round($avgMbps, 4)
        $record.peak_throughput_mbps = [Math]::Round([Math]::Max($peakWriteMbps, $peakProgressMbps), 4)
        $record.peak_progress_mbps = [Math]::Round($peakProgressMbps, 4)
        $record.ttfb_ms = if ($null -ne $published.first_byte_ms) { [Math]::Round([double]$published.first_byte_ms, 3) } else { $null }
        $record.header_latency_ms = if ($null -ne $published.header_latency_ms) { [Math]::Round([double]$published.header_latency_ms, 3) } else { $null }
        $record.cpu_ms = [Math]::Round($cpuMs, 3)
        $record.user_cpu_ms = [Math]::Round($userCpuMs, 3)
        $record.kernel_cpu_ms = [Math]::Round($kernelCpuMs, 3)
        $record.cpu_pct = [Math]::Round($cpuPct, 4)
        $record.peak_ram_mib = [Math]::Round($peakRam / 1048576.0, 3)
        $record.peak_private_mib = [Math]::Round($peakPrivate / 1048576.0, 3)
        $record.disk_write_mbps = [Math]::Round($diskWriteMbps, 4)
        $record.probe_ms = [Math]::Round([double]$storage.probe_ms, 3)
        $record.write_ms = [Math]::Round($writeMs, 3)
        $record.verify_ms = [Math]::Round([double]$storage.verify_ms, 3)
        $record.sync_ms = [Math]::Round([double]$storage.sync_ms, 3)
        $record.publish_ms = [Math]::Round([double]$storage.publish_ms, 3)
        $record.admission_wait_ms = [Math]::Round([double]$published.admission_wait_ms, 3)
        $record.retries = [int]$published.retries
        $record.worker_idle_ms = [Math]::Round([double]$published.worker_idle_ms, 3)
        $record.tail_ms = [Math]::Round([double]$published.tail_ms, 3)
        $record.splits = [int]$published.splits
        $record.queue_stalls = [int]$storage.queue_stalls
        $record.assembly_allocations = [int]$storage.assembly_allocations
        $record.copied_bytes = [int64]$storage.copied_bytes
        $record.workers_effective = [int]$published.workers
        $record.peak_workers = [int]$published.peak_workers
        $record.peak_requests = [int]$published.peak_requests
        $record.peak_h2_streams = [int]$published.peak_h2_streams
        $record.http1_responses = [int]$published.http1
        $record.http2_responses = [int]$published.http2
        $record.server_payload_requests = [int]$serverStats.payloadRequests
        $record.server_peak_concurrent = [int]$serverStats.peakConcurrentPayload
        $record.server_429 = [int]$serverStats.status429
        $record.server_503 = [int]$serverStats.status503
        $record.server_disconnects = [int]$serverStats.disconnects
        $record.server_bytes_offered = [int64]$serverStats.bytesOffered
    }
    catch {
        $record.error = $_.Exception.Message
    }
    finally {
        if ($null -ne $proc) {
            try { if (-not $proc.HasExited) { $proc.Kill($true) } } catch { Write-Verbose "Final kill: $($_.Exception.Message)" }
            $proc.Dispose()
        }
        if (Test-Path -LiteralPath $destPath) {
            Remove-Item -LiteralPath $destPath -Force -ErrorAction SilentlyContinue
        }
    }
    return [pscustomobject]$record
}

try {
    . ./scripts/environment.ps1
    $env:PATH = Get-DevPath

    $outFull = [IO.Path]::GetFullPath($OutputDir, $RepoRoot)
    $destFull = [IO.Path]::GetFullPath($DestinationRoot, $RepoRoot)
    [void][IO.Directory]::CreateDirectory($outFull)
    [void][IO.Directory]::CreateDirectory($destFull)

    if (-not $SkipBuild -and [string]::IsNullOrWhiteSpace($CliPath)) {
        Write-Output 'Building release velocitydm-cli...'
        cargo build --locked --release -p download-engine --bin velocitydm-cli
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    }
    $exe = if ([string]::IsNullOrWhiteSpace($CliPath)) {
        Join-Path $RepoRoot 'target\release\velocitydm-cli.exe'
    }
    else {
        [IO.Path]::GetFullPath($CliPath, $RepoRoot)
    }
    if (-not (Test-Path -LiteralPath $exe)) { throw "CLI binary not found: $exe" }
    $cliSha = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash.ToLowerInvariant()

    $baselineExe = if (-not [string]::IsNullOrWhiteSpace($CompareBaseline)) {
        [IO.Path]::GetFullPath($CompareBaseline, $RepoRoot)
    }
    else { '' }
    $baselineSha = if ($baselineExe) {
        if (-not (Test-Path -LiteralPath $baselineExe)) { throw "Baseline binary not found: $baselineExe" }
        (Get-FileHash -Algorithm SHA256 -LiteralPath $baselineExe).Hash.ToLowerInvariant()
    }
    else { '' }

    $driveLetter = [IO.Path]::GetPathRoot($destFull).Substring(0, 1)
    $drive = Get-PSDrive -Name $driveLetter -PSProvider FileSystem
    $os = Get-CimInstance Win32_OperatingSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $diskModel = Get-DiskModelForDrive -DriveLetter $driveLetter
    $powerScheme = (powercfg /getactivescheme) -join ' '
    $environment = [ordered]@{
        utc = [datetime]::UtcNow.ToString('o')
        suite = $Suite
        os = $os.Caption
        build = $os.BuildNumber
        cpu = $cpu.Name
        cores = $cpu.NumberOfCores
        logical_processors = $cpu.NumberOfLogicalProcessors
        ram_gib = [Math]::Round($os.TotalVisibleMemorySize / 1048576.0, 2)
        disk_model = $diskModel
        destination_drive = $driveLetter
        free_gib_start = [Math]::Round($drive.Free / 1GB, 2)
        power_scheme = $powerScheme.Trim()
        rust_version = (rustc --version).Trim()
        cargo_version = (cargo --version).Trim()
        node_version = (node -v).Trim()
        cli_path = $exe
        cli_sha256 = $cliSha
        baseline_path = if ($baselineExe) { $baselineExe } else { $null }
        baseline_sha256 = if ($baselineSha) { $baselineSha } else { $null }
    }
    $envJsonPath = Join-Path $outFull 'environment.json'
    $environment | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $envJsonPath -Encoding utf8NoBOM

    # Launch benchmark control server and drain stderr asynchronously to avoid pipe deadlock.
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
        $err = $serverErrTask.Result
        throw "bench-server failed to start: $err"
    }
    $ready = $readyLine | ConvertFrom-Json
    $controlUrl = "http://127.0.0.1:$($ready.controlPort)"
    $token = [string]$ready.token
    $rawPath = Join-Path $outFull 'raw-runs.jsonl'
    if (Test-Path -LiteralPath $rawPath) { Remove-Item -LiteralPath $rawPath -Force }
    $orderIndex = 0

    try {
        $activeVariants = if ($baselineExe) {
            @(
                @{ name = 'baseline'; path = $baselineExe },
                @{ name = 'candidate'; path = $exe }
            )
        }
        else {
            @(@{ name = 'current'; path = $exe })
        }

        if ($Suite -in 'sizes', 'all', 'quick') {
            $runSizes = if ($Suite -eq 'quick') { @('10MB', '100MB') } else { $Sizes }
            if (-not $SkipWarmup) {
                Write-Output 'Running excluded 10MB warm-up per mode...'
                foreach ($v in $activeVariants) {
                    foreach ($mode in $Modes) {
                        $orderIndex++
                        $rec = Invoke-SingleTrial -ExePath $v.path -Variant $v.name -BaseUrl $controlUrl -Token $token -Scenario 'size-10MB' -ServerConfig @{ sizeBytes = 10000000; protocol = 'http1'; filename = 'warmup-10MB.bin' } -Mode $mode -Round 0 -OrderIndex $orderIndex -Retries 2 -DestDir $destFull -TimeoutSeconds 120
                        $rec | ConvertTo-Json -Depth 5 -Compress | Add-Content -LiteralPath $rawPath -Encoding utf8NoBOM
                        Write-Output ("  warmup {0}/{1}: {2} ({3} MB/s)" -f $v.name, $mode, $rec.status, $rec.avg_throughput_mbps)
                    }
                }
            }
            foreach ($sizeLabel in $runSizes) {
                $sizeBytes = ConvertTo-SizeByte $sizeLabel
                $freeNow = (Get-PSDrive -Name $driveLetter -PSProvider FileSystem).Free
                $requiredBytes = [int64]($sizeBytes * 1.2 + 2GB)
                if ($freeNow -lt $requiredBytes) {
                    Write-Warning "Skipping $sizeLabel due to insufficient free space on ${driveLetter}: ($freeNow < $requiredBytes)"
                    foreach ($mode in $Modes) {
                        $orderIndex++
                        [ordered]@{
                            utc = [datetime]::UtcNow.ToString('o')
                            variant = 'current'
                            scenario = "size-$sizeLabel"
                            protocol = 'http1'
                            size_bytes = $sizeBytes
                            mode = $mode
                            round = 1
                            order_index = $orderIndex
                            status = 'skipped'
                            verified = $false
                            error = "insufficient disk space: $freeNow < $requiredBytes"
                        } | ConvertTo-Json -Compress | Add-Content -LiteralPath $rawPath -Encoding utf8NoBOM
                    }
                    continue
                }
                $sizeRounds = if ($sizeBytes -ge 5000000000L) { $LargeRounds } else { $Rounds }
                $timeoutSec = if ($sizeBytes -ge 10000000000L) { 900 } elseif ($sizeBytes -ge 5000000000L) { 600 } else { 180 }
                for ($round = 1; $round -le $sizeRounds; $round++) {
                    $modeOrder = @($Modes)
                    $shift = ($round - 1) % $modeOrder.Count
                    if ($shift -gt 0) { $modeOrder = @($modeOrder[$shift..($modeOrder.Count - 1)] + $modeOrder[0..($shift - 1)]) }
                    if ($round % 2 -eq 0) { [array]::Reverse($modeOrder) }
                    foreach ($mode in $modeOrder) {
                        $variantOrder = @($activeVariants)
                        if ($round % 2 -eq 0) { [array]::Reverse($variantOrder) }
                        foreach ($v in $variantOrder) {
                            $orderIndex++
                            $rec = Invoke-SingleTrial -ExePath $v.path -Variant $v.name -BaseUrl $controlUrl -Token $token -Scenario "size-$sizeLabel" -ServerConfig @{ sizeBytes = $sizeBytes; protocol = 'http1'; filename = "fixture-$sizeLabel.bin" } -Mode $mode -Round $round -OrderIndex $orderIndex -Retries 2 -DestDir $destFull -TimeoutSeconds $timeoutSec
                            $rec | ConvertTo-Json -Depth 5 -Compress | Add-Content -LiteralPath $rawPath -Encoding utf8NoBOM
                            Write-Output ("  size-{0} r{1} {2}/{3}: {4} {5} ms {6} MB/s" -f $sizeLabel, $round, $v.name, $mode, $rec.status, $rec.total_time_ms, $rec.avg_throughput_mbps)
                        }
                    }
                }
            }
        }

        if ($Suite -in 'profiles', 'all') {
            $profiles = @(
                @{
                    name = 'per-request-cap'
                    retries = 2
                    cfg = @{ sizeBytes = 10000000; protocol = 'http1'; perRequestBps = 4000000; latencyMs = 20; filename = 'per-req.bin' }
                },
                @{
                    name = 'aggregate-cap'
                    retries = 2
                    cfg = @{ sizeBytes = 10000000; protocol = 'http1'; aggregateBps = 16000000; latencyMs = 20; filename = 'aggregate.bin' }
                },
                @{
                    name = 'slow-segment'
                    retries = 2
                    cfg = @{ sizeBytes = 16000000; protocol = 'http1'; slowMode = 'first-socket'; slowRateBps = 3000000; fastRateBps = 32000000; filename = 'slow-seg.bin' }
                },
                @{
                    name = 'overload-429-503'
                    retries = 8
                    cfg = @{ sizeBytes = 10000000; protocol = 'http1'; maxConcurrentPayload = 3; inject503Count = 1; retryAfterSecs = 1; perRequestBps = 5000000; filename = 'overload.bin' }
                },
                @{
                    name = 'disconnects'
                    retries = 6
                    cfg = @{ sizeBytes = 10000000; protocol = 'http1'; disconnectCount = 2; disconnectAfterBytes = 1000000; disconnectSeed = 42; filename = 'disconnects.bin' }
                },
                @{
                    name = 'range-unsupported'
                    retries = 2
                    cfg = @{ sizeBytes = 10000000; protocol = 'http1'; rangeSupported = $false; filename = 'no-range.bin' }
                },
                @{
                    name = 'https-http2'
                    retries = 2
                    cfg = @{ sizeBytes = 100000000; protocol = 'http2'; filename = 'http2-100MB.bin' }
                }
            )
            foreach ($prof in $profiles) {
                $startRound = if ($SkipWarmup) { 1 } else { 0 }
                for ($round = $startRound; $round -le $Rounds; $round++) {
                    $modeOrder = @($Modes)
                    if ($round % 2 -eq 0) { [array]::Reverse($modeOrder) }
                    foreach ($mode in $modeOrder) {
                        $variantOrder = @($activeVariants)
                        if ($round % 2 -eq 0) { [array]::Reverse($variantOrder) }
                        foreach ($v in $variantOrder) {
                            $orderIndex++
                            $rec = Invoke-SingleTrial -ExePath $v.path -Variant $v.name -BaseUrl $controlUrl -Token $token -Scenario $prof.name -ServerConfig $prof.cfg -Mode $mode -Round $round -OrderIndex $orderIndex -Retries $prof.retries -DestDir $destFull -TimeoutSeconds 180
                            $rec | ConvertTo-Json -Depth 5 -Compress | Add-Content -LiteralPath $rawPath -Encoding utf8NoBOM
                            Write-Output ("  {0} r{1} {2}/{3}: {4} {5} ms {6} MB/s retries={7}" -f $prof.name, $round, $v.name, $mode, $rec.status, $rec.total_time_ms, $rec.avg_throughput_mbps, $rec.retries)
                        }
                    }
                }
            }
        }
    }
    finally {
        try {
            $null = Invoke-BenchApi -BaseUrl $controlUrl -Token $token -Method 'POST' -Path '/shutdown'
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
    }

    if (-not $baselineExe) {
        Write-Output 'Generating JSON and CSV summaries...'
        node benchmarks/summarize-benchmark.mjs $rawPath --env $envJsonPath --out-dir $outFull
        if ($LASTEXITCODE -ne 0) { throw 'summarize-benchmark.mjs failed' }
    }
}
finally {
    Pop-Location
}
