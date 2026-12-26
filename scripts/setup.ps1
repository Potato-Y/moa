# Downloads the two prebuilt runtimes moa needs into vendor/. Safe to run again.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$vendor = Join-Path (Split-Path $PSScriptRoot) 'vendor'
$packages = @(
    @{
        Name   = 'ghostty-vt'
        Url    = 'https://release.files.ghostty.org/libghostty-vt/1.1.0/ghostty-vt-1.1.0-x86_64-windows-gnu.zip'
        Sha256 = '60682358c929102311e06f73581359bbf2f14deeb6aa146ceb56d013755a2d7c'
        Files  = @{
            'ghostty-vt-1.1.0-x86_64-windows-gnu/bin/ghostty-vt.dll' = 'bin/ghostty-vt.dll'
            'ghostty-vt-1.1.0-x86_64-windows-gnu/lib/ghostty-vt.lib' = 'lib/ghostty-vt.lib'
            'ghostty-vt-1.1.0-x86_64-windows-gnu/LICENSE'            = 'LICENSE'
        }
    },
    @{
        # Stays at 1.24. Version 1.25 writes a question to the terminal into the middle of a
        # program's output, which breaks images: microsoft/terminal#19621.
        Name   = 'conpty'
        Url    = 'https://www.nuget.org/api/v2/package/Microsoft.Windows.Console.ConPTY/1.24.261001001'
        Sha256 = '4d6aaddc1d2385c9f5897df28f33879f699f8f2783315d5204cf3d8c3616ac5f'
        Files  = @{
            'runtimes/win-x64/native/conpty.dll'            = 'conpty.dll'
            'build/native/runtimes/x64/OpenConsole.exe'     = 'OpenConsole.exe'
        }
    }
)

New-Item -ItemType Directory -Force $vendor | Out-Null
foreach ($package in $packages) {
    $target = Join-Path $vendor $package.Name
    $stamp = Join-Path $target '.sha256'
    if ((Test-Path $stamp) -and (Get-Content $stamp) -eq $package.Sha256) {
        Write-Output "$($package.Name): up to date"
        continue
    }
    $archive = Join-Path $vendor "$($package.Name).zip"
    Invoke-WebRequest -UseBasicParsing $package.Url -OutFile $archive
    $actual = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne $package.Sha256) {
        Remove-Item $archive
        throw "$($package.Name): expected SHA-256 $($package.Sha256), got $actual"
    }
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        foreach ($entry in $package.Files.GetEnumerator()) {
            $path = Join-Path $target $entry.Value
            New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
            [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($entry.Key), $path, $true)
            # The file keeps its old time from the archive, and cargo would not notice the change.
            (Get-Item $path).LastWriteTime = Get-Date
        }
    } finally {
        $zip.Dispose()
    }
    Remove-Item $archive
    Set-Content -Encoding ascii $stamp $package.Sha256
    Write-Output "$($package.Name): installed"
}
