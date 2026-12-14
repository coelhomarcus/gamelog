<#
Installs the packed app, checks that it runs and uninstalls it. It uses the folders of the current
user, so it is meant for the machine of a CI and refuses to run where the app is installed.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$app = Join-Path $env:LOCALAPPDATA 'Uroboros.App'
if (Test-Path -LiteralPath $app) { throw "Uroboros is already installed in $app." }

function Invoke-Checked([string]$File, [string[]]$Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "$File $Arguments ended with $($process.ExitCode)." }
}

$setup = @(Get-ChildItem (Join-Path $root 'target\dist\velopack') -Filter '*-Setup.exe')
if ($setup.Count -ne 1) { throw 'There must be one installer in target\dist\velopack.' }

# What the user configured lives apart from the app and has to survive it.
$data = Join-Path $env:APPDATA 'Uroboros'
New-Item -ItemType Directory -Force -Path $data | Out-Null
$sentinel = Join-Path $data 'ci-sentinel.json'
Set-Content -LiteralPath $sentinel -Value '{}'

Invoke-Checked $setup[0].FullName @('--silent')
$executable = Join-Path $app 'current\Uroboros.exe'
if (-not (Test-Path -LiteralPath $executable)) { throw "The installer left no $executable." }
# What the installer itself asks of the app: it has to load and end at once, with no window.
Invoke-Checked $executable @('--veloapp-install', '0.0.0')
Write-Output 'The app was installed and runs.'

Invoke-Checked (Join-Path $app 'Update.exe') @('--silent', 'uninstall')
if (Test-Path -LiteralPath $executable) { throw 'The uninstaller left the app behind.' }
if (-not (Test-Path -LiteralPath $sentinel)) { throw 'The uninstaller removed the data of the user.' }
Remove-Item -LiteralPath $sentinel
Write-Output 'The app was uninstalled and the data of the user was kept.'
