# Unpacks the .NET 10 SDK into the account's home folder of the Windows virtual machine
# (owner's leave, 2026-12-29). Run inside the machine; `reset` takes it away again.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$folder = Join-Path $env:USERPROFILE 'dotnet'
if (-not (Test-Path (Join-Path $folder 'sdk\10.0.405'))) {
    $zip = Join-Path $env:TEMP 'dotnet-sdk.zip'
    curl.exe --fail --silent --show-error --location --retry 3 --output $zip `
        'https://builds.dotnet.microsoft.com/dotnet/Sdk/10.0.405/dotnet-sdk-10.0.405-win-x64.zip'
    if ($LASTEXITCODE -ne 0) { throw 'could not download the .NET SDK' }
    # SHA-512 from Microsoft's release metadata for .NET 10, read 2026-12-29.
    $sha512 = '0f6f74b00a3a610520f722ae54ef00fdd5039df797eae23f42ed705a0d7d156759ca4aedbf888f5039d60d75e9a547e330e03e3f73a567a06c519fb09237c282'
    if ((Get-FileHash -Algorithm SHA512 -Path $zip).Hash -ne $sha512) { throw "$zip has another hash" }
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    tar.exe -xf $zip -C $folder
    if ($LASTEXITCODE -ne 0) { throw 'could not unpack the .NET SDK' }
    Remove-Item $zip
}
& (Join-Path $folder 'dotnet.exe') --list-sdks
