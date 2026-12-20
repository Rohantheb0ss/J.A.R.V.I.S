# Run explicitly as the current user after building the console executable.
[CmdletBinding()]
param([string]$Executable = (Join-Path $PSScriptRoot '..\target\debug\jarvis.exe'))
$ErrorActionPreference = 'Stop'
$binary = Get-Item -LiteralPath $Executable
if ($binary.Name -ne 'jarvis.exe' -or $binary.PSIsContainer) { throw 'Select the built jarvis.exe.' }
$directory = Join-Path $env:LOCALAPPDATA 'Jarvis\ChromeHost'
$manifest = Join-Path $directory 'org.jarvis.paired.json'
$key = 'HKCU:\Software\Google\Chrome\NativeMessagingHosts\org.jarvis.paired'
if (Test-Path -LiteralPath $key) {
    $registered = (Get-Item -LiteralPath $key).GetValue('')
    if ($registered -ne $manifest) { throw 'Another host already owns this registration.' }
}
[void][IO.Directory]::CreateDirectory($directory)
$config = @{
    name = 'org.jarvis.paired'
    description = 'J.A.R.V.I.S. local Chrome bridge'
    path = $binary.FullName
    type = 'stdio'
    allowed_origins = @('chrome-extension://gpioompgcdpmkcomlfemglmlcggpcacg/')
} | ConvertTo-Json
[IO.File]::WriteAllText($manifest, $config, [Text.UTF8Encoding]::new($false))
if (-not (Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
Set-Item -LiteralPath $key -Value $manifest
Write-Output "Registered the Chrome native host for this user at $manifest"
