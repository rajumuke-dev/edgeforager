# The release build pins the repository, tag and SHA-256 of each executable.
& {
    $ErrorActionPreference = 'Stop'
    $repo = '@REPO@'
    $tag = '@TAG@'
    if ($IsLinux -or $IsMacOS) {
        $detected = if ($IsMacOS) { 'macOS' } else { 'Linux' }
        throw "$detected detected. Run the $detected installer instead: curl -fsSL https://github.com/$repo/releases/latest/download/install.sh | bash"
    }
    $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    $asset = switch ($arch) {
        'X64'   { 'edgeforager-windows-x64.exe' }
        'Arm64' { 'edgeforager-windows-arm64.exe' }
        default { throw "No prebuilt EdgeForager package for Windows $arch. See docs/desktop.md to build from source." }
    }
    Write-Host "Detected Windows ($arch) - installing $asset ($tag)..."
    $hashes = @{
        'edgeforager-windows-x64.exe' = '@edgeforager-windows-x64.exe@'
        'edgeforager-windows-arm64.exe' = '@edgeforager-windows-arm64.exe@'
    }
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\EdgeForager'
    [void][IO.Directory]::CreateDirectory($dir)
    $tmp = Join-Path $dir "$([guid]::NewGuid()).exe"
    try {
        if (Get-Command gh -ErrorAction SilentlyContinue) {
            gh auth status --hostname github.com *> $null
            $signedIn = $LASTEXITCODE -eq 0
        } else {
            $signedIn = $false
        }
        if ($signedIn) {
            gh release download $tag -R "github.com/$repo" -p $asset -O $tmp
            if ($LASTEXITCODE) { throw "Could not download $asset." }
        } else {
            Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/$tag/$asset" -OutFile $tmp
        }
        if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $hashes[$asset]) {
            throw "Invalid SHA-256 for $asset. Installation cancelled."
        }
        & $tmp live --help | Out-Null
        if ($LASTEXITCODE) { throw "Cannot run $asset on this computer." }
        $dest = Join-Path $dir 'edgeforager.exe'
        if ([IO.File]::Exists($dest)) {
            [IO.File]::Replace($tmp, $dest, [System.Management.Automation.Language.NullString]::Value)
        } else {
            [IO.File]::Move($tmp, $dest)
        }
    } finally {
        if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) }
    }
    Write-Host "EdgeForager $tag installed for Windows ($arch)."
    Write-Host "Run the guided setup wizard (auto-detects your GPU and recommends a local or hosted model):"
    Write-Host '  & "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" live --setup'
}
