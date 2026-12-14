<#
Builds the app as it is distributed and, with -Installer, packs the installer and the update
packages into target\dist\velopack.

Packing needs vpk, a .NET tool (with the .NET 8 SDK or a later one):
    dotnet tool install -g vpk --version 1.2.161
Keep that version equal to the one of the `velopack` crate.
#>
param(
    [switch]$Installer,
    # Markdown shown with the release.
    [string]$ReleaseNotes
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
# The installer names the folder of the app after this, in %LOCALAPPDATA%, and removes all of it
# when uninstalling. `Uroboros` is the folder of the covers the app already keeps there.
$packId = 'Uroboros.App'
$target = 'x86_64-pc-windows-msvc'

Push-Location $root
$flags = $env:RUSTFLAGS
try {
    $metadata = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'uroboros-desktop').version

    # With the C runtime inside, the app opens on a Windows that never had Visual C++ installed.
    # The target is named so that build scripts are left without the flag.
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --release --locked -p uroboros-desktop --target $target
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }

    $publish = Join-Path $root 'target\dist\publish'
    if (Test-Path -LiteralPath $publish) { Remove-Item -LiteralPath $publish -Recurse -Force }
    New-Item -ItemType Directory -Path $publish | Out-Null
    $executable = Join-Path $publish 'Uroboros.exe'
    Copy-Item "target\$target\release\uroboros-desktop.exe" $executable
    Write-Output "Built $executable ($version)"

    if ($Installer) {
        if (-not (Get-Command vpk -ErrorAction SilentlyContinue)) {
            throw 'vpk is missing: dotnet tool install -g vpk --version 1.2.161'
        }
        # A release already in the output folder becomes the base of a smaller, delta update.
        $output = Join-Path $root 'target\dist\velopack'
        $arguments = @(
            'pack'
            '--packId', $packId
            '--packVersion', $version
            '--packDir', $publish
            '--mainExe', 'Uroboros.exe'
            '--packTitle', 'Uroboros'
            '--packAuthors', 'Uroboros'
            '--icon', (Join-Path $root 'crates\desktop\assets\icon.ico')
            '--channel', 'win'
            '--outputDir', $output
            # Only the installer and the update packages: there is one way to install.
            '--noPortable'
        )
        if ($ReleaseNotes) {
            $arguments += '--releaseNotes', (Resolve-Path -LiteralPath $ReleaseNotes).ProviderPath
        }
        vpk @arguments
        if ($LASTEXITCODE -ne 0) { throw 'vpk could not pack the app.' }
        Write-Output "Packed $output"
    }
} finally {
    $env:RUSTFLAGS = $flags
    Pop-Location
}
