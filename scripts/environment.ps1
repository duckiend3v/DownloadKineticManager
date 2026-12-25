#requires -Version 7.2
function Get-ProbeLayout {
    $project = Split-Path -Parent $PSScriptRoot
    $localTools = Join-Path $project '.dev-tools'
    $gnu = 'x86_64-pc-windows-gnu'
    $msvc = 'x86_64-pc-windows-msvc'
    $rustHome = $env:RUSTUP_HOME ?? (Join-Path $HOME '.rustup')
    $stable = Join-Path $rustHome "toolchains\stable-$msvc"
    $gnuBin = Join-Path $localTools "rust\lib\rustlib\$gnu\bin\self-contained"
    return $project, $localTools, $gnu, $msvc, $stable, $gnuBin
}

function Get-DevPath {
    $root, $tools, $null, $null, $toolchain, $null = Get-ProbeLayout
    $paths = @("$root\node_modules\.bin", $env:PATH, "$toolchain\bin", "$tools\rust\bin", "$tools\node_modules\.bin", $tools)
    $hint = Join-Path $tools 'pnpm-directory.txt'
    if (Test-Path -LiteralPath $hint) {
        $dir = Get-Content -LiteralPath $hint -First 1
        if ($dir -and [IO.Path]::IsPathFullyQualified($dir) -and (Test-Path -LiteralPath "$dir\pnpm.cmd")) {
            $paths += $dir
        }
    }
    return $paths -join ';'
}

function Get-ToolPath {
    param([string[]]$Names)
    foreach ($name in $Names) {
        $tool = Get-Command $name -CommandType Application -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if ($tool) { return $tool.Source }
    }
}

function Test-NodeVersion {
    param([version]$Version, [string]$Lts)
    # The workspace runs TypeScript directly and uses pnpm 11.
    return [bool]$Lts -and $Version.Major -ge 24
}

function Get-WebViewVersion {
    $id = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    foreach ($root in 'HKCU:\Software', 'HKLM:\Software\WOW6432Node', 'HKLM:\Software') {
        $v = Get-ItemPropertyValue "$root\Microsoft\EdgeUpdate\Clients\$id" pv -ErrorAction SilentlyContinue
        if ($v -as [version] -and [version]$v -gt [version]'0.0.0.0') { return $v }
    }
}

function Get-SdkVersion {
    $roots = @($env:WindowsSdkDir)
    foreach ($key in 'HKLM:\SOFTWARE', 'HKLM:\SOFTWARE\WOW6432Node') {
        $roots += Get-ItemPropertyValue "$key\Microsoft\Windows Kits\Installed Roots" KitsRoot10 -ErrorAction SilentlyContinue
    }
    $roots += Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10'
    foreach ($root in ($roots | Where-Object { $_ } | Select-Object -Unique)) {
        foreach ($dir in (Get-ChildItem "$root\Lib" -Directory -ErrorAction SilentlyContinue |
                    Sort-Object Name -Descending)) {
            $v = $dir.Name
            $missing = @("Lib\$v\um\x64\kernel32.lib", "Lib\$v\ucrt\x64\ucrt.lib",
                "Include\$v\um\Windows.h", "Include\$v\ucrt\stdio.h", "bin\$v\x64\rc.exe") |
                Where-Object { !(Test-Path -LiteralPath (Join-Path $root $_)) }
            if (!$missing) { return $v }
        }
    }
}

function Get-MsvcVersion {
    $vs = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
    $paths = @(Get-ToolPath cl.exe)
    if (Test-Path $vs) {
        $paths += & $vs -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\cl.exe'
    }
    foreach ($path in $paths) {
        if ($path -and (Test-Path (Join-Path (Split-Path $path) 'link.exe'))) {
            return (Get-Item $path).VersionInfo.ProductVersion
        }
    }
}
