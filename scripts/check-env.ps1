#requires -Version 7.2
param([switch]$Json)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\environment.ps1"
$project, $localTools, $gnu, $msvc, $null, $gnuBin = Get-ProbeLayout
if (!$IsWindows) { throw 'Run on Windows x64.' }
$results = [Collections.Generic.List[object]]::new()

function Add-Result {
    param($Name, $Ok, $Detail, $Source = '')
    $results.Add([pscustomobject]@{
            Name   = $Name
            Status = if ($Ok) { 'PASS' } else { 'FAIL' }
            Detail = if ($Detail) { "$Detail" } else { 'Not detected' }
            Source = $Source
        })
}

function Test-CommandVersion {
    param($Name, $Names, $Pattern, $Arguments = @('--version'))
    $path = Get-ToolPath $Names
    if (!$path) { Add-Result -Name $Name -Ok $false -Detail $null; return }
    try {
        $lines = @(& $path @Arguments 2>&1)
        $ok = $LASTEXITCODE -eq 0 -and $lines[0] -match $Pattern
        if ($ok -and $Name -in 'Rust', 'Cargo') {
            $ok = [version]($lines[0].Split(' ')[1]) -ge $rustFloor
        }
        Add-Result -Name $Name -Ok $ok -Detail $lines[0] -Source $path
    }
    catch { Add-Result -Name $Name -Ok $false -Detail $_.Exception.Message -Source $path }
}

function Test-RustBuild {
    param([switch]$Fallback)
    $target = $msvc
    if ($Fallback) {
        $target = $gnu
        $env:PATH = "$gnuBin;$env:PATH"
        $env:CARGO_ENCODED_RUSTFLAGS = @('--sysroot', "$localTools\rust", '-C', 'link-self-contained=yes') -join [char]31
    }
    $log = @(& cargo.exe run --offline --quiet --target $target 2>&1)
    $ok = $LASTEXITCODE -eq 0 -and $log -contains 'rust-ok'
    Add-Result -Name "Rust $target" -Ok $ok -Detail ($log | Select-Object -First 1)
}

$workspace = Get-Content -LiteralPath (Join-Path $project 'Cargo.toml') -Raw
$rustFloor = [version]([regex]::Match($workspace, '(?m)^rust-version\s*=\s*"([\d.]+)"').Groups[1].Value)
$original = @{}
foreach ($key in 'PATH', 'CARGO_HOME', 'CARGO_TARGET_DIR', 'CARGO_ENCODED_RUSTFLAGS', 'COREPACK_ENABLE_NETWORK', 'RUSTUP_AUTO_INSTALL') {
    $original[$key] = [Environment]::GetEnvironmentVariable($key)
}
$temp = Join-Path ([IO.Path]::GetTempPath()) ("velocitydm-" + [guid]::NewGuid())
New-Item -ItemType Directory $temp | Out-Null
Push-Location $temp
try {
    $env:COREPACK_ENABLE_NETWORK = '0'
    $env:RUSTUP_AUTO_INSTALL = '0'
    $env:PATH = Get-DevPath
    $env:CARGO_HOME = "$temp\cargo-home"
    $env:CARGO_TARGET_DIR = "$temp\target"
    Test-CommandVersion -Name Git -Names git.exe -Pattern '^git version'
    Test-CommandVersion -Name Rust -Names rustc.exe -Pattern '^rustc \d+\.\d+\.\d+ '
    Test-CommandVersion -Name Cargo -Names cargo.exe -Pattern '^cargo \d+\.\d+\.\d+ '
    Test-CommandVersion -Name Rustfmt -Names rustfmt.exe -Pattern '^rustfmt '
    Test-CommandVersion -Name Clippy -Names cargo-clippy.exe -Pattern '^clippy '
    foreach ($entry in @{'MSVC' = Get-MsvcVersion; 'Windows SDK' = Get-SdkVersion; 'WebView2' = Get-WebViewVersion }.GetEnumerator()) {
        Add-Result -Name $entry.Key -Ok ([bool]$entry.Value) -Detail $entry.Value
    }
    $node = Get-ToolPath node.exe
    try {
        if (!$node) { throw 'Node.js not found' }
        $info = & $node -p 'JSON.stringify([process.versions.node,process.release.lts,process.arch,6*7])' | ConvertFrom-Json
        $ok = ($LASTEXITCODE -eq 0 -and $info[3] -eq 42 -and $info[2] -eq 'x64' -and (Test-NodeVersion $info[0] $info[1]))
        Add-Result -Name 'Node.js LTS' -Ok $ok -Detail ($info -join ' ') -Source $node
    }
    catch { Add-Result -Name 'Node.js LTS' -Ok $false -Detail $_.Exception.Message }
    Test-CommandVersion -Name pnpm -Names @('pnpm.cmd', 'pnpm.exe') -Pattern '^\d+\.\d+\.\d+'
    Test-CommandVersion -Name 'Tauri CLI' -Names @('tauri.cmd', 'tauri.exe', 'cargo-tauri.exe') -Pattern '^(tauri-cli|tauri|cargo-tauri) 2\.'
    Test-CommandVersion -Name FFmpeg -Names ffmpeg.exe -Pattern '^ffmpeg version' -Arguments @('-version')
    if ((Get-ToolPath cargo.exe) -and (Get-ToolPath rustc.exe)) {
        New-Item -ItemType Directory src | Out-Null
        Set-Content Cargo.toml @('[package]', 'name = "velocitydm_probe"', 'version = "0.0.0"', 'edition = "2024"', "rust-version = `"$rustFloor`"", '[workspace]')
        Set-Content src/main.rs -NoNewline (@('fn main() {', '    println!("rust-ok");', '}', '') -join [char]10)
        Copy-Item "$project\rustfmt.toml" .
        foreach ($step in 'fmt', 'check', 'clippy') {
            $options = switch ($step) {
                fmt { @('fmt', '--check') }
                check { @('check', '--offline', '--quiet') }
                clippy { @('clippy', '--offline', '--quiet', '--', '-D', 'warnings') }
            }
            $log = @(& cargo.exe @options 2>&1)
            $ok = $LASTEXITCODE -eq 0
            Add-Result -Name "cargo $step" -Ok $ok -Detail $(if ($ok) { 'OK' } else { $log[0] })
        }
        Test-RustBuild
        if ($results[-1].Status -eq 'FAIL' -and (Test-Path "$gnuBin\x86_64-w64-mingw32-gcc.exe")) {
            Test-RustBuild -Fallback
        }
    }
}
finally {
    Pop-Location
    foreach ($key in $original.Keys) { [Environment]::SetEnvironmentVariable($key, $original[$key]) }
    if ((Split-Path $temp -Leaf) -match '^velocitydm-[a-f0-9-]{36}$' -and
        (Split-Path $temp) -eq [IO.Path]::GetTempPath().TrimEnd('\')) {
        Remove-Item -LiteralPath $temp -Recurse -Force
    }
}
if ($Json) { ConvertTo-Json -InputObject $results } else { $results | Format-Table Name, Status, Detail -AutoSize -Wrap }
if ($results.Status -contains 'FAIL') { exit 1 }
exit 0
