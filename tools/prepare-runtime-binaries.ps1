[CmdletBinding(DefaultParameterSetName = 'Local')]
param(
    [Parameter(ParameterSetName = 'Local', Mandatory = $true)]
    [string]$SourceDir,

    [Parameter(ParameterSetName = 'Release', Mandatory = $true)]
    [ValidatePattern('^https?://')]
    [string]$ReleaseBaseUrl
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$destinationDir = Join-Path $repoRoot 'src-tauri\binaries'
$assets = @(
    [pscustomobject]@{
        Name = 'ffmpeg-x86_64-pc-windows-gnu.exe'
        Sha256 = '8E5F30B03FACC9106F3270930C4D53298CF33F190AE2C42C71693C18604FC76C'
        Size = 173194752
    }
    [pscustomobject]@{
        Name = 'ffprobe-x86_64-pc-windows-gnu.exe'
        Sha256 = '6E1299F085DEA061A658A01ED1BFDF98C57B67A04FBABF3E212CE18F3D5E649E'
        Size = 172976128
    }
    [pscustomobject]@{
        Name = 'mpv-x86_64-pc-windows-gnu.exe'
        Sha256 = '96339A3869BDBAEB4DDE87BD38BADA73DFDD7AC36A9B8B3139A27D947E5DC1F0'
        Size = 123271680
    }
    [pscustomobject]@{
        Name = 'd3dcompiler_43.dll'
        Sha256 = '4B074A3976399DC735484F5D43D04B519B7BDEE8AC719D9AB8ED6BD4E6BE0345'
        Size = 4481992
    }
)

if ($PSCmdlet.ParameterSetName -eq 'Local') {
    $resolvedSource = (Resolve-Path -LiteralPath $SourceDir).Path
    if (-not (Test-Path -LiteralPath $resolvedSource -PathType Container)) {
        throw "SourceDir is not a directory: $SourceDir"
    }
}

foreach ($asset in $assets) {
    $destination = Join-Path $destinationDir $asset.Name
    $temporary = "$destination.download"

    try {
        if ($PSCmdlet.ParameterSetName -eq 'Release') {
            $uri = "$($ReleaseBaseUrl.TrimEnd('/'))/$($asset.Name)"
            Write-Host "Downloading $($asset.Name)..."
            Invoke-WebRequest -Uri $uri -OutFile $temporary -UseBasicParsing
        }
        else {
            $source = Join-Path $resolvedSource $asset.Name
            if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
                throw "Required runtime binary is missing: $source"
            }
            if ((Resolve-Path -LiteralPath $source).Path -ne $destination) {
                Copy-Item -LiteralPath $source -Destination $temporary -Force
            }
        }

        if ($PSCmdlet.ParameterSetName -eq 'Local' -and
            (Resolve-Path -LiteralPath $source).Path -eq $destination) {
            $candidate = $destination
        }
        else {
            $candidate = $temporary
        }

        $item = Get-Item -LiteralPath $candidate
        if ($item.Length -ne $asset.Size) {
            throw "Size mismatch for $($asset.Name): expected $($asset.Size), got $($item.Length)"
        }

        $actualHash = (Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash
        if ($actualHash -ne $asset.Sha256) {
            throw "SHA-256 mismatch for $($asset.Name): expected $($asset.Sha256), got $actualHash"
        }

        if ($candidate -ne $destination) {
            Move-Item -LiteralPath $candidate -Destination $destination -Force
        }
        Write-Host "Verified $($asset.Name)"
    }
    finally {
        if (Test-Path -LiteralPath $temporary) {
            Remove-Item -LiteralPath $temporary -Force
        }
    }
}

Write-Host 'All runtime binaries are ready.'

