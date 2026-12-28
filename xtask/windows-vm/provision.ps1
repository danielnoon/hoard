# Installs the toolchain of CI's windows job. `cargo xtask windows-vm provision` copies
# it and rust-toolchain.toml into the account's home folder and runs it over SSH, as an
# administrator. Each piece is skipped when it is there already.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$downloads = Join-Path $env:TEMP 'hoard-provision'
New-Item -ItemType Directory -Force -Path $downloads | Out-Null

function Get-File($url, $name) {
    $file = Join-Path $downloads $name
    curl.exe --fail --silent --show-error --location --retry 3 --output $file $url
    if ($LASTEXITCODE -ne 0) { throw "could not download $url" }
    $file
}

function Assert-Hash($file, $sha256) {
    $found = (Get-FileHash -Algorithm SHA256 -Path $file).Hash
    if ($found -ne $sha256) { throw "$file has the SHA-256 $found, not $sha256" }
}

function Invoke-Installer($file, $arguments) {
    $process = Start-Process -FilePath $file -ArgumentList $arguments -Wait -PassThru
    # 3010: done, and a restart is wanted. The machine is shut down after this script.
    if (@(0, 3010) -notcontains $process.ExitCode) {
        throw "$file exited with status $($process.ExitCode)"
    }
}

# The folder takes the place of any other of the program's, so that a new pin wins.
function Add-ToPath($program, $folder) {
    $path = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $kept = @($path -split ';' | Where-Object { $_ -and $_ -notlike "C:\tools\$program\*" })
    [Environment]::SetEnvironmentVariable('Path', (($kept + $folder) -join ';'), 'Machine')
}

# Git
$git = "$env:ProgramFiles\Git\cmd\git.exe"
if (-not ((Test-Path $git) -and ((& $git --version) -match '2\.56\.1\.windows\.2'))) {
    Write-Host 'Installing Git...'
    $url = 'https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/Git-2.56.1.2-64-bit.exe'
    $file = Get-File $url 'git.exe'
    Assert-Hash $file '4666c08263a3d9e2b2631cc27a4b4b4fac67ce9815470b8fe10219dc09bd8b1f'
    Invoke-Installer $file '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /SP-'
}
# What is sent is checked out as it is, and the repository is another account's to Git.
& $git config --system core.autocrlf false
if ($LASTEXITCODE -ne 0) { throw 'git config failed' }
& $git config --system --replace-all safe.directory C:/hoard
if ($LASTEXITCODE -ne 0) { throw 'git config failed' }

# Visual Studio Build Tools 2022
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
function Find-BuildTools {
    if (Test-Path $vswhere) {
        & $vswhere -products * -property installationPath -requires `
            Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
            Microsoft.VisualStudio.Component.Windows11SDK.26100
    }
}
if (-not (Find-BuildTools)) {
    Write-Host 'Installing Visual Studio Build Tools 2022 (this takes a while)...'
    $file = Get-File 'https://aka.ms/vs/17/release/vs_buildtools.exe' 'vs_buildtools.exe'
    # It has no published hash: its signature is what says whose it is.
    $signature = Get-AuthenticodeSignature -FilePath $file
    if ($signature.Status -ne 'Valid' -or
        $signature.SignerCertificate.Subject -notlike 'CN=Microsoft Corporation,*') {
        throw "$file is not signed by Microsoft: $($signature.Status)"
    }
    Invoke-Installer $file ('--quiet --wait --norestart --nocache' +
        ' --add Microsoft.VisualStudio.Workload.VCTools' +
        ' --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64' +
        ' --add Microsoft.VisualStudio.Component.Windows11SDK.26100')
    if (-not (Find-BuildTools)) {
        throw 'Build Tools installed, but the C++ tools or the Windows SDK are not there'
    }
}

# rustup and the pinned toolchain
$rustup = "$env:USERPROFILE\.cargo\bin\rustup.exe"
if (-not (Test-Path $rustup)) {
    Write-Host 'Installing rustup...'
    $url = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
    $file = Get-File $url 'rustup-init.exe'
    $published = Get-File "$url.sha256" 'rustup-init.exe.sha256'
    # The hash is the file's first word.
    $sha256 = ((Get-Content $published -Raw).Trim() -split '\s+')[0]
    Assert-Hash $file $sha256
    & $file -y --quiet --default-toolchain none --profile minimal
    if ($LASTEXITCODE -ne 0) { throw "rustup-init exited with status $LASTEXITCODE" }
}
Push-Location $PSScriptRoot
& $rustup toolchain install
if ($LASTEXITCODE -ne 0) { throw "rustup exited with status $LASTEXITCODE" }

# nasm and ffmpeg, at the pins of the windows job
function Install-Zip($program, $url, $sha256) {
    $name = [IO.Path]::GetFileNameWithoutExtension($url)
    $folder = "C:\tools\$program\$name"
    if (-not (Test-Path $folder)) {
        Write-Host "Installing $program..."
        $file = Get-File $url "$program.zip"
        Assert-Hash $file $sha256
        $unpacked = Join-Path $downloads $program
        if (Test-Path $unpacked) { Remove-Item -Recurse -Force $unpacked }
        Expand-Archive -Path $file -DestinationPath $unpacked
        New-Item -ItemType Directory -Force -Path "C:\tools\$program" | Out-Null
        # Moved whole, so that the folder is there only once all of it is.
        Move-Item -Path $unpacked -Destination $folder
    }
    $exe = Get-ChildItem -Path $folder -Recurse -Filter "$program.exe" | Select-Object -First 1
    if (-not $exe) { throw "$folder holds no $program.exe" }
    Add-ToPath $program $exe.DirectoryName
    $exe.FullName
}
$nasm = Install-Zip 'nasm' `
    'https://www.nasm.us/pub/nasm/releasebuilds/3.02/win64/nasm-3.02-win64.zip' `
    '161d0bfaff53c2f9e9f3e69fd0672323ebabafd1268976a5cec11be92a19aee7'
$ffmpeg = Install-Zip 'ffmpeg' `
    'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n9.1-7-gb19b76de55-win64-gpl-shared-9.1.zip' `
    '65b78c3dd8e2885e1ac98f8ff39ae04fde4d88e9373fe30f24b87a4644ff3df4'

# The repository a run pushes to.
if (-not (Test-Path 'C:\hoard\.git')) {
    & $git init --quiet C:\hoard
    if ($LASTEXITCODE -ne 0) { throw 'git init failed' }
}

Remove-Item -Recurse -Force $downloads

Write-Host 'Provisioned:'
& $git --version
Write-Host "Build Tools: $(Find-BuildTools)"
& $rustup --version
& "$env:USERPROFILE\.cargo\bin\rustc.exe" --version
& "$env:USERPROFILE\.cargo\bin\cargo.exe" --version
& $nasm -v
(& $ffmpeg -version)[0]
Pop-Location
exit 0
