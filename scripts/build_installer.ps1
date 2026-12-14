# Builds the Windows installer: dist\OpenDesk-<version>-windows-x86_64-setup.exe
#
#   powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1
#
# Needs Rust, Python and Inno Setup 6.3 or newer. -SkipBuild packages the release build that is already there.
param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

$iscc = @(
    (Get-Command iscc -ErrorAction SilentlyContinue).Source
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'ISCC.exe not found: install Inno Setup 6 (winget install JRSoftware.InnoSetup)' }

Push-Location $root
try {
    $version = (Select-String -Path crates/app/Cargo.toml -Pattern '^version' | Select-Object -First 1).Line.Split('"')[1]

    if (-not $SkipBuild) {
        cargo build --release -p opendesk
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    }
    python scripts/gen_notices.py x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'gen_notices.py failed' }

    $stage = Join-Path $root 'target\installer-stage'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force "$stage\licenses" | Out-Null
    Copy-Item target/release/opendesk.exe, LICENSE, README.md, THIRD-PARTY-NOTICES.md $stage
    # The plugin guide and its examples, at the path the app names.
    New-Item -ItemType Directory -Force "$stage\docs" | Out-Null
    Copy-Item docs/PLUGINS.md "$stage\docs"
    Copy-Item docs/examples "$stage\docs" -Recurse
    Copy-Item assets/icons/LICENSE-APACHE-2.0.txt "$stage\licenses"
    # The notices file names the font licence OFL-1.1.txt.
    Copy-Item assets/fonts/OFL.txt "$stage\licenses\OFL-1.1.txt"

    & $iscc /Qp "/DAppVersion=$version" "/DStageDir=$stage" packaging\windows\opendesk.iss
    if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }
    Get-Item "dist\OpenDesk-$version-windows-x86_64-setup.exe"
}
finally {
    Pop-Location
}
