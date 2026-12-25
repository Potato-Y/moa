# Builds dist\moa-<version>-x64.zip, a folder that runs without installation, and
# dist\moa-<version>-x64-setup.exe, which installs the same files.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)

& "$PSScriptRoot\setup.ps1"

# Everything linked into moa.exe has to be usable under the MIT license.
$licenses = cargo tree --edges normal --target x86_64-pc-windows-gnu --prefix none --format '{p}|{l}'
if ($LASTEXITCODE) { throw 'cargo tree failed' }
$refused = $licenses | Where-Object { $_ -and ($_ -split '\|')[1] -notmatch '\bMIT\b' }
if ($refused) { throw "These crates are not available under the MIT license:`n$($refused -join "`n")" }

cargo build --release --locked --bin moa
if ($LASTEXITCODE) { throw 'cargo build failed' }

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$built = (Get-Item target\release\moa.exe).VersionInfo.ProductVersion
if ($built -ne $version) { throw "assets\moa.rc says $built, Cargo.toml says $version" }
$name = "moa-$version-x64"
$folder = "dist\$name"
if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
New-Item -ItemType Directory $folder -Force | Out-Null
Copy-Item -Destination $folder -Path @(
    'target\release\moa.exe'
    'target\release\ghostty-vt.dll'
    'target\release\conpty.dll'
    'target\release\OpenConsole.exe'
    'LICENSE'
    'THIRD-PARTY-NOTICES.txt'
)

Compress-Archive -Path $folder -DestinationPath "$folder.zip" -Force

$places = @("${env:ProgramFiles(x86)}\Inno Setup 6", "$env:LOCALAPPDATA\Programs\Inno Setup 6")
$compiler = Get-Command (@('ISCC.exe') + $places.ForEach({ "$_\ISCC.exe" })) -ErrorAction Ignore |
    Select-Object -First 1
if (-not $compiler) { throw 'Install Inno Setup 6 first: winget install JRSoftware.InnoSetup' }
& $compiler /Qp "/DVersion=$version" scripts\installer.iss
if ($LASTEXITCODE) { throw 'Inno Setup failed' }

foreach ($file in "$folder.zip", "$folder-setup.exe") {
    Write-Output $file
    Write-Output "SHA-256 $((Get-FileHash $file -Algorithm SHA256).Hash.ToLower())"
}
