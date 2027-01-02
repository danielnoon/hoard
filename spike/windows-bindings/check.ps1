# The crate's format and lints, in the virtual machine: it is empty on any other system.
Set-Location (Join-Path $PSScriptRoot 'native')
cargo fmt --check
if ($LASTEXITCODE -ne 0) { exit 1 }
cargo clippy --release --locked -- -D warnings
exit $LASTEXITCODE
