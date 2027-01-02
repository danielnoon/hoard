# Builds the program over the generated C#, into out\program.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
# The SDK unpacked by get-dotnet.ps1 in the virtual machine, or the runner's own.
$dotnet = Join-Path $env:USERPROFILE 'dotnet\dotnet.exe'
if (-not (Test-Path $dotnet)) { $dotnet = (Get-Command dotnet).Source }
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'
& $dotnet build (Join-Path $here 'program\Bindings.csproj') -c Release -o (Join-Path $here 'out\program') --nologo
if ($LASTEXITCODE -ne 0) { throw 'the program did not build' }
