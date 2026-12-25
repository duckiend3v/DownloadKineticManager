#requires -Version 7.2
param([switch]$InstallLocal, [switch]$GnuProbe)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\environment.ps1"
$project, $localTools, $gnu, $msvc, $stable, $gnuBin = Get-ProbeLayout
$checker = Join-Path $PSScriptRoot 'check-env.ps1'
$report = & "$PSHOME\pwsh.exe" -NoProfile -File $checker -Json | ConvertFrom-Json
if (!$report) { throw 'Environment check did not return a report.' }
$failed = @($report | Where-Object Status -EQ FAIL | Select-Object -ExpandProperty Name)
$report | Format-Table Name, Status, Detail -Wrap
if ('MSVC' -in $failed -or 'Windows SDK' -in $failed) {
    Write-Output 'With administrator approval, select Desktop development with C++ and a Windows SDK in Visual Studio Installer.'
}
Write-Output "See $project\docs\DEVELOPMENT.md for repairs."
if (!$InstallLocal) {
    Write-Output 'Audit only. Use -InstallLocal for missing portable tools. Add -GnuProbe for an isolated x64 smoke test.'
    exit [int]($failed.Count -gt 0)
}

function Save-VerifiedArchive {
    param([uri]$Uri, [string]$Hash, [string]$Destination)
    if ($Uri.Scheme -ne 'https' -or $Hash -notmatch '^[0-9a-f]{64}$') { throw 'Invalid archive metadata.' }
    & curl.exe -fsSL --proto '=https' --max-time 180 --connect-timeout 15 $Uri.AbsoluteUri -o $Destination
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $Destination).Hash -ne $Hash) {
        throw "Download or SHA-256 verification failed for $Uri"
    }
}

function Copy-RustComponent {
    param([string]$Component, [string]$Target)
    $key = "[pkg.$Component.target.$Target]"
    $part = $manifest.Split($key, [StringSplitOptions]::None)
    if ($part.Count -ne 2) { throw "No matching Rust archive for $key" }
    $section = $part[1].Split('[', 2)[0]
    $url = [regex]::Match($section, 'xz_url = "(https://static\.rust-lang\.org/dist/[^"]+)"').Groups[1].Value
    $hash = [regex]::Match($section, 'xz_hash = "([^"]+)"').Groups[1].Value
    $archive = Join-Path $stage "$Component.tar.xz"
    Save-VerifiedArchive -Uri $url -Hash $hash -Destination $archive
    & tar.exe -xf $archive -C $stage
    if ($LASTEXITCODE) { throw "Cannot extract $Component" }
    $folder = Join-Path $stage ([IO.Path]::GetFileName($url).Replace('.tar.xz', ''))
    $payload = (Get-Content "$folder\components" -First 1)
    $sub = if ($Target -eq $gnu) { 'lib' } else { 'bin' }
    Copy-Item -LiteralPath "$folder\$payload\$sub" -Destination "$localTools\rust" -Recurse -Force
}

New-Item -ItemType Directory -Force "$localTools\rust" | Out-Null
$pnpmPath = ($report | Where-Object Name -EQ pnpm).Source
if ($pnpmPath -and 'pnpm' -notin $failed -and $pnpmPath.EndsWith('.cmd')) {
    $hint = Join-Path $localTools 'pnpm-directory.txt'
    if (!(Test-Path $hint)) { Set-Content $hint (Split-Path $pnpmPath) }
}
$stage = Join-Path $localTools ([guid]::NewGuid().ToString())
New-Item -ItemType Directory $stage | Out-Null
try {
    $components = @{}
    foreach ($name in 'Rustfmt', 'Clippy') {
        $entry = $report | Where-Object Name -EQ $name
        if (!$entry.Source) { $components["$($name.ToLowerInvariant())-preview"] = $msvc }
    }
    if ($GnuProbe -and "Rust $msvc" -in $failed -and !(Test-Path "$gnuBin\x86_64-w64-mingw32-gcc.exe")) {
        $components['rust-std'] = $gnu
        $components['rust-mingw'] = $gnu
    }
    $manifestPath = "$stable\lib\rustlib\multirust-channel-manifest.toml"
    if ($components.Count -and (Test-Path $manifestPath)) {
        $manifest = Get-Content $manifestPath -Raw
        foreach ($key in ($components.Keys | Sort-Object -Descending)) {
            Copy-RustComponent -Component $key -Target $components[$key]
        }
    }
    elseif ($components.Count) {
        Write-Warning 'No stable MSVC rustup manifest. Follow the Rust instructions in DEVELOPMENT.md.'
    }
    if (!($report | Where-Object Name -EQ 'Tauri CLI').Source -and 'pnpm' -notin $failed -and 'Node.js LTS' -notin $failed) {
        if (!(Test-Path "$localTools\package.json")) { Set-Content "$localTools\package.json" '{"private":true}' }
        $pnpm = ($report | Where-Object Name -EQ pnpm).Source
        $oldCI = $env:CI
        try {
            $env:CI = 'true'
            & $pnpm --dir $localTools add --ignore-scripts --reporter=append-only --config.fetch-retries=1 --config.fetch-timeout=45000 '@tauri-apps/cli@2'
        }
        finally { $env:CI = $oldCI }
        if ($LASTEXITCODE) { throw 'Local Tauri CLI installation failed.' }
    }
    if (!($report | Where-Object Name -EQ FFmpeg).Source) {
        $url = 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip'
        $hash = (Invoke-RestMethod "$url.sha256" -TimeoutSec 20).Trim()
        Save-VerifiedArchive -Uri $url -Hash $hash -Destination "$stage\ffmpeg.zip"
        & tar.exe -xf "$stage\ffmpeg.zip" -C $stage '*/bin/ffmpeg.exe'
        if ($LASTEXITCODE) { throw 'FFmpeg extraction failed.' }
        Copy-Item "$stage\ffmpeg-*\bin\ffmpeg.exe" $localTools
    }
}
finally {
    if ((Split-Path $stage) -eq $localTools -and (Split-Path $stage -Leaf) -as [guid]) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
& "$PSHOME\pwsh.exe" -NoProfile -File $checker
exit $LASTEXITCODE
