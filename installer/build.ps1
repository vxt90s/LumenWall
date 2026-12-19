[CmdletBinding()]
param(
    [string]$DxcDirectory = $env:LUMENWALL_DXC_DIR,
    [string]$InnoCompiler = $env:LUMENWALL_ISCC
)

$ErrorActionPreference = "Stop"

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$target = "x86_64-pc-windows-msvc"
$release = Join-Path $root "target\$target\release"
$dist = [System.IO.Path]::GetFullPath((Join-Path $root "dist"))
$stage = [System.IO.Path]::GetFullPath((Join-Path $dist "LumenWall-Release"))
$script = Join-Path $PSScriptRoot "LumenWall.iss"

if (-not $DxcDirectory) {
    $DxcDirectory = Join-Path $root "tools\dxc"
}

if (-not $InnoCompiler) {
    $foundCompiler = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($foundCompiler) {
        $InnoCompiler = $foundCompiler.Source
    }
}

if (-not $InnoCompiler -or -not (Test-Path -LiteralPath $InnoCompiler -PathType Leaf)) {
    throw "ISCC.exe was not found. Pass -InnoCompiler or set LUMENWALL_ISCC."
}

$files = [ordered]@{}
foreach ($name in @("dxc.exe", "dxcompiler.dll", "LICENCE-MIT.txt", "LICENSE-LLVM.txt", "LICENSE-MS.txt", "LICENSE.TXT", "ThirdPartyNotices.txt")) {
    $files["tools\dxc\$name"] = (Resolve-Path -LiteralPath (Join-Path $DxcDirectory $name)).Path
}
foreach ($name in @("LICENSE", "THIRD-PARTY-NOTICES.txt")) {
    $files[$name] = (Resolve-Path -LiteralPath (Join-Path $root $name)).Path
}
$files["shaders\examples\anime_multiverse.hlsl"] = (Resolve-Path -LiteralPath (Join-Path $root "assets\shaders\anime_multiverse.hlsl")).Path
$files["shaders\examples\nebula_drift.hlsl"] = (Resolve-Path -LiteralPath (Join-Path $root "assets\shaders\nebula_drift.hlsl")).Path
$files["shaders\examples\synthwave_grid.hlsl"] = (Resolve-Path -LiteralPath (Join-Path $root "assets\shaders\synthwave_grid.hlsl")).Path

# Keep local source paths out of Rust panic messages in shipped executables.
$originalFlags = $env:CARGO_ENCODED_RUSTFLAGS
$flags = if ($originalFlags) { $originalFlags } else { $env:RUSTFLAGS -split '\s+' }
try {
    $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + @(
        "--remap-path-prefix=$HOME=/home",
        "--remap-path-prefix=$root=/LumenWall"
    ) | Where-Object { $_ }) -join [char]31
    & cargo build --manifest-path (Join-Path $root "Cargo.toml") --target-dir (Join-Path $root "target") --workspace --release --target $target
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $originalFlags
}
if ($LASTEXITCODE -ne 0) {
    throw "Cargo release build failed with exit code $LASTEXITCODE"
}

foreach ($exe in @("lumenwall-daemon.exe", "lumenwall-studio.exe")) {
    $files[$exe] = (Resolve-Path -LiteralPath (Join-Path $release $exe)).Path
}

# Check for locked files before changing the existing release.
foreach ($name in $files.Keys) {
    $dest = Join-Path $stage $name
    if ($files[$name] -ne $dest -and (Test-Path -LiteralPath $dest)) {
        [IO.File]::Open($dest, 'Open', 'Write', 'None').Dispose()
    }
}
New-Item -ItemType Directory -Force -Path (Join-Path $stage "tools\dxc") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage "shaders\examples") | Out-Null
foreach ($name in $files.Keys) {
    $dest = Join-Path $stage $name
    if ($files[$name] -ne $dest) {
        Copy-Item -LiteralPath $files[$name] -Destination $dest
    }
}

& $InnoCompiler $script
if ($LASTEXITCODE -ne 0) {
    throw "Inno Setup compiler failed with exit code $LASTEXITCODE"
}

Get-Item (Join-Path $dist "LumenWall-Setup.exe") |
    Select-Object FullName, Length, LastWriteTime
