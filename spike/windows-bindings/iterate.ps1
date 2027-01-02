# One try in the Windows virtual machine, where the SDK is unpacked into the account's folder.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
& (Join-Path $here 'get-dotnet.ps1')
cargo build -p hoard-server --locked
if ($LASTEXITCODE -ne 0) { throw 'could not build the server' }
& (Join-Path $here 'generate.ps1')
& (Join-Path $here 'build.ps1')
& (Join-Path $here 'run.ps1')
exit $LASTEXITCODE
