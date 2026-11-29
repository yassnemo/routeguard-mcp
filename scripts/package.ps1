[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('x86_64-pc-windows-msvc', 'x86_64-pc-windows-gnu', 'x86_64-unknown-linux-gnu', 'x86_64-apple-darwin', 'aarch64-apple-darwin')]
    [string]$Target,
    [Parameter(Mandatory)]
    [ValidatePattern('^v\d+\.\d+\.\d+(-[A-Za-z0-9.\-]+)?$')]
    [string]$Tag,
    [string]$BinaryDirectory
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$name = "routeguard-$Tag-$Target"
$windows = $Target -match '-windows-'
$exe = if ($windows) { 'routeguard.exe' } else { 'routeguard' }
if (-not $BinaryDirectory) { $BinaryDirectory = Join-Path $repo "target/$Target/release" }
$binary = Join-Path $BinaryDirectory $exe
$expected = 'routeguard ' + $Tag.Substring(1)
if ((& $binary --version) -ne $expected -or $LASTEXITCODE -ne 0) {
    throw "Binary version must match $Tag"
}

$base = Join-Path $repo 'target/packages'
$assets = Join-Path $base 'assets'
$stage = Join-Path $base $name
New-Item -ItemType Directory -Force -Path $assets, $stage | Out-Null
Copy-Item -LiteralPath $binary -Destination $stage -Force
$packageFiles = @(
    'LICENSE-MIT'
    'LICENSE-APACHE'
    'README.md'
    'routeguard.example.toml'
    'docs/architecture.md'
    'docs/data-model.md'
    'docs/development.md'
    'docs/limitations.md'
    'docs/mcp.md'
    'docs/quick-start.md'
    'docs/rules.md'
    'evaluations/ground_truth/astro.json'
    'evaluations/reports/windows-x86_64.md'
)
foreach ($file in $packageFiles) {
    $destination = Join-Path $stage $file
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
    Copy-Item -LiteralPath (Join-Path $repo $file) -Destination $destination -Force
}
if (-not $windows) {
    & chmod +x (Join-Path $stage $exe)
    if ($LASTEXITCODE -ne 0) { throw 'Could not set the executable permission' }
}
$archive = Join-Path $assets ($name + $(if ($windows) { '.zip' } else { '.tar.gz' }))
if ($windows) {
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive -Force
} else {
    & tar -czf $archive -C $stage .
    if ($LASTEXITCODE -ne 0) { throw 'tar failed' }
}

$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash.ToLowerInvariant()
$filename = Split-Path -Leaf $archive
[IO.File]::WriteAllText("$archive.sha256", "$hash  $filename`n", [Text.Encoding]::ASCII)
$verify = Join-Path $base "verified-$name"
New-Item -ItemType Directory -Force -Path $verify | Out-Null
if ($windows) {
    Expand-Archive -LiteralPath $archive -DestinationPath $verify -Force
} else {
    & tar -xzf $archive -C $verify
    if ($LASTEXITCODE -ne 0) { throw 'Could not unpack release archive' }
}
$missing = $packageFiles | Where-Object { -not (Test-Path -LiteralPath (Join-Path $verify $_) -PathType Leaf) }
if ($missing) { throw ('Unpacked archive is missing: ' + ($missing -join ', ')) }
$packaged = Join-Path $verify $exe
if ((& $packaged --version) -ne $expected -or $LASTEXITCODE -ne 0) {
    throw 'Unpacked executable failed the version check'
}
& $packaged scan (Join-Path $repo 'tests/fixtures/astro-valid') --fail-on error
if ($LASTEXITCODE -ne 0) { throw 'Unpacked executable failed the fixture scan' }
