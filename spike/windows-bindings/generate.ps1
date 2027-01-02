# Builds the spike's library and writes the C# of both its crates into program\generated.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot

# The generator, from the commit decision 0218 names. Outside the repository.
$commit = '87f91dd4dd1a62768233e34a099bd40a35c39aca'
$root = Join-Path $env:USERPROFILE "uniffi-bindgen-cs-$($commit.Substring(0, 8))"
$generator = Join-Path $root 'bin\uniffi-bindgen-cs.exe'
if (-not (Test-Path $generator)) {
    cargo install --locked --git https://github.com/dennisameling/uniffi-bindgen-cs --rev $commit --root $root uniffi-bindgen-cs
    if ($LASTEXITCODE -ne 0) { throw 'could not install the generator' }
}

Push-Location (Join-Path $here 'native')
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'could not build the library' }
    $out = Join-Path $here 'program\generated'
    if (Test-Path $out) { Remove-Item -Recurse -Force $out }
    & $generator --no-format --config (Join-Path $here 'bindings.toml') --out-dir $out target\release\hoard_windows_spike.dll
    if ($LASTEXITCODE -ne 0) { throw 'could not generate the C#' }
} finally { Pop-Location }
Get-ChildItem $out | ForEach-Object { "$($_.Name)  $($_.Length) bytes" }
