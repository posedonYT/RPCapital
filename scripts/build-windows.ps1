$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$nsis = Get-Command makensis.exe -ErrorAction SilentlyContinue
if ($nsis) { $makensis = $nsis.Source }
else { $makensis = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe' }
if (!(Test-Path $makensis)) { throw 'Install NSIS 3 and add makensis.exe to PATH.' }
cargo test --locked
if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
cargo build --locked --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Windows build failed.' }
New-Item -ItemType Directory -Force dist | Out-Null
& $makensis /WX installer/windows.nsi
if ($LASTEXITCODE -ne 0) { throw 'Installer build failed.' }
Get-ChildItem dist/*-Setup-x64.exe | ForEach-Object {
    $hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  dist/$($_.Name)"
} | Set-Content -Encoding ascii dist/SHA256SUMS.txt
