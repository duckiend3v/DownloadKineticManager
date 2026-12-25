#requires -Version 7.2
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\environment.ps1"
foreach ($case in @(
        @('20.18.0', 'test', $false),
        @('20.19.0', 'test', $false),
        @('22.11.0', 'test', $false),
        @('22.12.0', 'test', $false),
        @('24.0.0', 'test', $true),
        @('26.0.0', '', $false),
        @('26.0.0', 'test', $true)
    )) {
    if ((Test-NodeVersion -Version $case[0] -Lts $case[1]) -ne $case[2]) { throw "Unexpected Node result: $case" }
}
if (Get-ToolPath 'velocitydm-nonexistent-command.exe') { throw 'Unexpected executable' }
Write-Output 'PASS: 8 unit cases'
$before = $env:PATH
$report = & "$PSHOME\pwsh.exe" -NoProfile -File "$PSScriptRoot\check-env.ps1" -Json | ConvertFrom-Json
$code = $LASTEXITCODE
foreach ($name in 'Git', 'Rust', 'Cargo', 'Rustfmt', 'Clippy', 'MSVC', 'Windows SDK', 'WebView2', 'Node.js LTS', 'pnpm', 'Tauri CLI', 'FFmpeg') {
    if (@($report | Where-Object Name -EQ $name).Count -ne 1) { throw "Missing or duplicate row: $name" }
}
if ($code -ne [int]($report.Status -contains 'FAIL')) { throw 'Incorrect exit status' }
if (($report | Where-Object Name -EQ MSVC).Status -eq 'FAIL' -and !$code) { throw 'MSVC failure masked' }
$summary = & "$PSHOME\pwsh.exe" -NoProfile -File "$PSScriptRoot\setup-dev.ps1"
if ($LASTEXITCODE -ne $code -or !($summary -match 'Audit only')) { throw 'Unexpected default setup behavior' }
if ($env:PATH -ne $before) { throw 'Unexpected PATH change' }
Write-Output 'PASS: inventory, readiness exit code and default audit'
foreach ($name in 'Node.js LTS', 'cargo fmt', 'cargo check', 'cargo clippy') {
    if (($report | Where-Object Name -EQ $name).Status -ne 'PASS') { throw "Failed: $name" }
}
if (!($report | Where-Object { $_.Name -like 'Rust x86_64-*' -and $_.Status -eq 'PASS' -and $_.Detail -eq 'rust-ok' })) {
    throw 'No successful Windows Rust execution'
}
Write-Output 'PASS: Node execution, Rust formatting, type check, lint and native binary smoke test'
