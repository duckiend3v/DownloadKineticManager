#requires -Version 7.2
[CmdletBinding(DefaultParameterSetName='Install')]
param(
 [Parameter(Mandatory,ParameterSetName='Install')][string[]]$ExtensionId,
 [Parameter(ParameterSetName='Install')][string]$BinDir = "$PSScriptRoot\..\target\debug",
 [Parameter(Mandatory,ParameterSetName='Remove')][switch]$Unregister
)
$ErrorActionPreference = 'Stop'
$base = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'DKM'
$name = 'app.dkm.desktop'
if ($env:DKM_DATA_DIR) {
 if (![IO.Path]::IsPathFullyQualified($env:DKM_DATA_DIR)) { throw 'Absolute data directory required' }
 $base = $env:DKM_DATA_DIR
 $name += '.isolated'
}
$root = Join-Path $base 'Native'
$manifest = Join-Path $root 'host.json'
$keys = 'Google\Chrome','Microsoft\Edge','BraveSoftware\Brave-Browser' | ForEach-Object {
 "HKCU:\Software\$_\NativeMessagingHosts\$name"
}
if ((Test-Path -LiteralPath $root) -and ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid IPC directory' }
if ($Unregister) {
 foreach ($key in $keys) {
  if ((Test-Path -LiteralPath $key) -and (Get-Item -LiteralPath $key).GetValue('') -eq $manifest) {
   $entry = Get-Item -LiteralPath $key
   if ($entry.SubKeyCount -eq 0 -and $entry.ValueCount -eq 1) {
    Remove-Item -LiteralPath $key
   } else {
    Clear-ItemProperty -LiteralPath $key -Name '(default)'
   }
  }
 }
 if (Test-Path -LiteralPath $manifest) { Remove-Item -LiteralPath $manifest }
 return
}
if (!$ExtensionId.Count) { throw 'Missing Chromium extension ID' }
foreach ($id in $ExtensionId) {
 if ($id -cnotmatch '\A[a-p]{32}\z') { throw 'Invalid Chromium extension ID' }
}
$exe = (Resolve-Path -LiteralPath "$BinDir\dkm-native.exe").Path
if (!(Test-Path -LiteralPath "$BinDir\dkm.exe" -PathType Leaf)) { throw 'Missing desktop binary' }
foreach ($key in $keys) {
 if ((Test-Path -LiteralPath $key) -and (Get-Item -LiteralPath $key).GetValue('') -ne $manifest) { throw "Foreign registration at $key" }
}
$dir = [IO.Directory]::CreateDirectory($root)
if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Invalid IPC directory' }
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
$acl = [Security.AccessControl.DirectorySecurity]::new()
$acl.SetAccessRuleProtection($true,$false)

$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
[IO.FileSystemAclExtensions]::SetAccessControl($dir,$acl)
$manifestData = @{
 name=$name
 description='DKM Browser Integration'
 type='stdio'
 path=$exe
 allowed_origins=@($ExtensionId | ForEach-Object { "chrome-extension://$_/" })
} | ConvertTo-Json
$temp = Join-Path $root ([IO.Path]::GetRandomFileName())
try {
 [IO.File]::WriteAllText($temp, $manifestData)
 [IO.File]::Move($temp, $manifest, $true)
} finally {
 if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
}
foreach ($key in $keys) {
 if (!(Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
 Set-Item -LiteralPath $key -Value $manifest
}
