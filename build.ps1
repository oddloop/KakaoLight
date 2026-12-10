<#
.SYNOPSIS
    Builds KakaoLight.exe from source using rustc and Windows SDK rc.exe (zero external crates).
#>
[CmdletBinding()]
param(
    [string]$Output = (Join-Path $PSScriptRoot "KakaoLight.exe")
)

$ErrorActionPreference = "Stop"

$srcDir  = Join-Path $PSScriptRoot "src"
$rsPath  = Join-Path $srcDir "KakaoLight.rs"
$rcPath  = Join-Path $srcDir "KakaoLight.rc"
$resPath = Join-Path $srcDir "KakaoLight.res"

if (-not (Get-Command rustc -ErrorAction SilentlyContinue)) {
    throw "rustc not found in PATH. Install Rust (MSVC toolchain) via https://rustup.rs/"
}

# Locate latest Windows 10/11 SDK rc.exe and matching Include\um + Include\shared directories
$kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10"
$rcExe = $null
$incUm = $null
$incShared = $null

$sdkVersions = Get-ChildItem -Directory (Join-Path $kitsRoot "bin") -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending

foreach ($ver in $sdkVersions) {
    $candRc     = Join-Path $kitsRoot "bin\$($ver.Name)\x64\rc.exe"
    $candUm     = Join-Path $kitsRoot "Include\$($ver.Name)\um"
    $candShared = Join-Path $kitsRoot "Include\$($ver.Name)\shared"
    if ((Test-Path $candRc) -and (Test-Path $candUm) -and (Test-Path $candShared)) {
        $rcExe     = $candRc
        $incUm     = $candUm
        $incShared = $candShared
        Write-Host "Using Windows SDK $($ver.Name)"
        break
    }
}

if (-not $rcExe) {
    throw "Windows 10/11 SDK rc.exe not found under '$kitsRoot'. Install Windows SDK via Visual Studio Build Tools."
}

Write-Host "Compiling Win32 resources..."
& $rcExe /nologo "/I$incUm" "/I$incShared" /fo $resPath $rcPath
if ($LASTEXITCODE -ne 0) {
    throw "rc.exe failed with exit code $LASTEXITCODE"
}

$outParent = Split-Path -Parent $Output
if ($outParent -and -not (Test-Path $outParent)) {
    New-Item -ItemType Directory -Force -Path $outParent | Out-Null
}

Write-Host "Compiling KakaoLight with $(rustc --version)..."
& rustc $rsPath -O -C lto=thin -C debuginfo=0 -C strip=symbols `
    "--remap-path-prefix=$PSScriptRoot=." `
    -C "link-arg=$resPath" -C "link-arg=/DEBUG:NONE" -o $Output
if ($LASTEXITCODE -ne 0) {
    throw "rustc failed with exit code $LASTEXITCODE"
}

$info = Get-Item $Output
Write-Host ("Built {0} ({1:N0} bytes)" -f $info.FullName, $info.Length)
