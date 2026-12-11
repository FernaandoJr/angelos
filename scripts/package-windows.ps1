[CmdletBinding()]
param(
    [string] $Tag,
    [string] $Iscc = 'ISCC.exe'
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
    $version = ($metadata.packages | Where-Object name -eq 'angelos').version
    if (!$version -or ($Tag -and $Tag -cne "v$version")) {
        throw "Expected release tag v$version, received '$Tag'."
    }

    cargo test --locked --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
    cargo build --release --locked --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }

    $output = Join-Path $repo "target/dist/v$version"
    New-Item -ItemType Directory -Force -Path $output | Out-Null
    $binary = Join-Path $metadata.target_directory 'x86_64-pc-windows-msvc/release/angelos.exe'
    $portable = Join-Path $output "Angelos-$version-Windows-x64.zip"
    $setup = Join-Path $output "Angelos-$version-Setup.exe"
    Compress-Archive -LiteralPath $binary -DestinationPath $portable -Force

    & $Iscc "/DAppVersion=$version" "/DAppBinary=$binary" "/O$output" (Join-Path $repo 'installer/angelos.iss')
    if ($LASTEXITCODE -ne 0) { throw 'Installer build failed.' }

    Get-FileHash -LiteralPath $portable,$setup -Algorithm SHA256 |
        ForEach-Object { '{0}  {1}' -f $_.Hash.ToLowerInvariant(), (Split-Path -Leaf $_.Path) } |
        Set-Content -LiteralPath (Join-Path $output 'SHA256SUMS.txt') -Encoding ascii
    Write-Host "Packages ready at $output"
} finally {
    Pop-Location
}
