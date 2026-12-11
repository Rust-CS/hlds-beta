[CmdletBinding()]
param(
    [string]$OutputDirectory = 'target\windows-server',
    [string]$ArchivePath = 'target\goldrust-windows.zip'
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $repo
try {
    cargo build --release --locked -p goldsrc-server --target-dir target
    if ($LASTEXITCODE -ne 0) {
        throw "Server build failed with exit code $LASTEXITCODE."
    }

    $package = (New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
    $files = @(
        'target\release\goldsrc-server.exe'
        'server.windows.example.toml'
        'server.windows.100.toml'
        'docs\windows-server.md'
        'docs\extended-player-limit.md'
        'docs\pawn-plugins.md'
        'examples\pawn\goldrust_demo.sma'
        'examples\pawn\goldrust_demo.amxx'
        'LICENSE-MIT'
        'LICENSE-APACHE'
    )
    $packageFiles = foreach ($file in $files) {
        $destination = Join-Path $package (Split-Path -Leaf $file)
        Copy-Item -LiteralPath $file -Destination $destination -Force
        $destination
    }
    Compress-Archive -LiteralPath $packageFiles -DestinationPath $ArchivePath -Force
    Write-Output (Resolve-Path -LiteralPath $ArchivePath).Path
} finally {
    Pop-Location
}
