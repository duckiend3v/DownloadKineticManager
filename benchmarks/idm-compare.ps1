<#
Alternating DKM CLI versus IDM comparison on one loopback origin.

IDM is driven only through its documented command line
(IDMan.exe /d <url> /p <folder> /f <name> /n); its settings are not
changed. DKM runs the release CLI. Both download the same object from the
same bench-server instance into the same folder, one product at a time.

Timing: DKM from process start to exit (includes probe, verify, sync and
publication). IDM from the /d command to the moment the final file exists
with the full length and can be opened exclusively (IDM has released it).
Every output is verified by SHA-256 and deleted. Round 0 is a warm-up.
Results are JSON lines in -Out; the server's per-burst log is kept beside it.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][long]$SizeBytes,
    [ValidateRange(1, 30)][int]$Rounds = 5,
    [string[]]$Vdm = @('adaptive'),
    [string]$CliPath = 'target/release/velocitydm-cli.exe',
    # Optional second DKM binary; its modes run as products named base-<mode>.
    [string]$BaselineCli = '',
    [switch]$NoIdm,
    [string]$Destination = 'work/idm-compare',
    [string]$Out = 'work/idm-compare.jsonl',
    [int]$Port = 18080,
    [string[]]$ServerArgs = @(),
    [int]$PauseSeconds = 5,
    [int]$TimeoutSeconds = 300
)
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$idm = (Get-ItemProperty 'HKCU:\Software\DownloadManager').ExePath
if (-not $idm -or -not (Test-Path $idm)) { throw 'IDM is not installed for this user' }
$idmVersion = (Get-ItemProperty 'HKCU:\Software\DownloadManager').idmvers
$cli = [IO.Path]::GetFullPath((Join-Path $root $CliPath))
$baseCli = if ($BaselineCli) { [IO.Path]::GetFullPath((Join-Path $root $BaselineCli)) } else { '' }
$dest = [IO.Path]::GetFullPath((Join-Path $root $Destination))
$outFile = [IO.Path]::GetFullPath((Join-Path $root $Out))
New-Item -ItemType Directory -Force $dest | Out-Null
$serverLog = [IO.Path]::ChangeExtension($outFile, '.server.jsonl')

function Get-Sha256([string]$Path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}
function Test-Released([string]$Path, [long]$Length) {
    if (-not (Test-Path -LiteralPath $Path)) { return $false }
    if ((Get-Item -LiteralPath $Path).Length -ne $Length) { return $false }
    try {
        $s = [IO.File]::Open($Path, 'Open', 'Read', 'None'); $s.Dispose(); return $true
    } catch { return $false }
}
function Get-VdmArgs([string]$Mode) {
    switch ($Mode) {
        'single' { @('--workers', '1', '--fixed') }
        'static' { @('--workers', '8', '--fixed') }
        'adaptive' { @('--workers', '8') }
        default {
            # staticN / adaptiveN[bK]: N workers, fixed or adaptive, K KiB blocks.
            if ($Mode -match '^(static|adaptive)(\d+)(?:b(\d+))?$') {
                @('--workers', $matches[2]) + $(if ($matches[1] -eq 'static') { @('--fixed') } else { @() }) +
                $(if ($matches[3]) { @('--block-kib', $matches[3]) } else { @() })
            } else { throw "unknown mode $Mode" }
        }
    }
}

$name = 'bench-object.bin'
$psi = [Diagnostics.ProcessStartInfo]::new('node')
foreach ($a in @((Join-Path $root 'benchmarks\bench-server.mjs'), '--serve', '--port', "$Port", '--size-bytes', "$SizeBytes", '--protocol', 'http1', '--filename', $name, '--log', $serverLog) + @($ServerArgs | ForEach-Object { $_ -split ',' } | Where-Object { $_ })) {
    $psi.ArgumentList.Add($a)
}
$psi.RedirectStandardOutput = $true
$psi.UseShellExecute = $false
$server = [Diagnostics.Process]::Start($psi)
try {
    $ready = $server.StandardOutput.ReadLine() | ConvertFrom-Json
    $url = $ready.url
    $sha = $ready.sha256
    # Keep draining: the server prints a line per burst and would block on a full pipe.
    $null = $server.StandardOutput.BaseStream.CopyToAsync([IO.Stream]::Null)
    $modes = @($Vdm | ForEach-Object { $_ -split ',' })
    $products = @($modes | ForEach-Object { "dkm-$_" })
    if ($baseCli) { $products += @($modes | ForEach-Object { "base-$_" }) }
    if (-not $NoIdm) { $products += 'idm' }
    for ($round = 0; $round -le $Rounds; $round++) {
        $order = if ($round % 2) { [array]::Reverse(($o = $products.Clone())); $o } else { $products }
        foreach ($p in $order) {
            Start-Sleep -Seconds $PauseSeconds
            $file = Join-Path $dest "$p-r$round.bin"
            Remove-Item -LiteralPath $file -ErrorAction SilentlyContinue
            $sw = [Diagnostics.Stopwatch]::StartNew()
            $status = 'ok'
            if ($p -eq 'idm') {
                Start-Process -FilePath $idm -ArgumentList @('/d', $url, '/p', "`"$dest`"", '/f', (Split-Path $file -Leaf), '/n')
                while (-not (Test-Released $file $SizeBytes)) {
                    if ($sw.Elapsed.TotalSeconds -gt $TimeoutSeconds) { $status = 'timeout'; break }
                    Start-Sleep -Milliseconds 10
                }
            } else {
                $mode = $p.Substring($p.IndexOf('-') + 1)
                $exe = if ($p.StartsWith('base-')) { $baseCli } else { $cli }
                $proc = Start-Process -FilePath $exe -ArgumentList (@($url, "`"$file`"") + (Get-VdmArgs $mode)) -NoNewWindow -PassThru -RedirectStandardOutput "$dest\cli.out"
                if (-not $proc.WaitForExit($TimeoutSeconds * 1000)) { $proc.Kill(); $status = 'timeout' }
                elseif ($proc.ExitCode -ne 0) { $status = "exit $($proc.ExitCode)" }
            }
            $ms = $sw.Elapsed.TotalMilliseconds
            $actual = if (Test-Path -LiteralPath $file) { Get-Sha256 $file } else { '' }
            $verified = $status -eq 'ok' -and $actual -eq $sha
            [ordered]@{
                utc = [DateTime]::UtcNow.ToString('o'); product = $p; round = $round
                size_bytes = $SizeBytes; elapsed_ms = [math]::Round($ms, 1)
                mbps = if ($verified) { [math]::Round($SizeBytes / 1e6 / ($ms / 1000), 2) } else { $null }
                status = $status; verified = $verified; idm_version = $idmVersion
                server_args = ($ServerArgs -join ' ')
            } | ConvertTo-Json -Compress | Add-Content -LiteralPath $outFile
            Remove-Item -LiteralPath $file -ErrorAction SilentlyContinue
            Write-Host ("{0,-14} r{1} {2,8:N0} ms {3}" -f $p, $round, $ms, $(if ($verified) { 'verified' } else { $status }))
        }
    }
} finally {
    if (-not $server.HasExited) { $server.Kill() }
}
