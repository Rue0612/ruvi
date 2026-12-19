#Requires -Version 5.1
<#
.SYNOPSIS
Installs Ruvi on Windows from its GitHub releases (decision 0030).

.DESCRIPTION
Downloads the Windows executable, checks its SHA-256 against the release's
SHA256SUMS, and installs it to %LOCALAPPDATA%\Programs\ruvi\bin without
administrator rights. Re-running updates. It never edits PATH or the
registry and never writes config.toml (Ruvi writes its shipped config on
first start). See `:help install`.

  irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1 | iex
  & ([scriptblock]::Create((irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1))) -Version v0.1.0

.PARAMETER Version
Install this release, such as v0.1.0 (default: the latest).

.PARAMETER Dir
Install directory (default: %LOCALAPPDATA%\Programs\ruvi\bin).

.PARAMETER Uninstall
Remove ruvi.exe from the install directory; keep config and data.
#>
[CmdletBinding()]
param(
    [string]$Version = '',
    [string]$Dir = '',
    [switch]$Uninstall
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Windows PowerShell's progress bar slows downloads down a lot.
$ProgressPreference = 'SilentlyContinue'

$RepoUrl = 'https://github.com/Rue0612/ruvi'
$ExeName = 'ruvi.exe'
$AssetName = 'ruvi-x86_64-windows.exe.gz'
$ChecksumsFile = 'SHA256SUMS'
$DefaultInstallDir = Join-Path $env:LOCALAPPDATA 'Programs\ruvi\bin'
$DataDir = Join-Path $env:APPDATA 'ruvi'
$VersionPattern = '^v[0-9]'
# Tests only: a local directory holding the assets, used in place of the
# GitHub release. Anything but an existing local directory is refused, so it
# cannot point the script at another server.
$BaseOverride = $env:RUVI_INSTALL_BASE_URL

function Exit-Install([string]$Message) {
    throw "ruvi install: $Message"
}

function Assert-Platform {
    # Only the x86_64 build is released and tested; Windows on Arm is refused
    # rather than run untested under emulation.
    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
        Exit-Install "unsupported CPU: $env:PROCESSOR_ARCHITECTURE (only x86_64 Windows is supported)"
    }
}

function Get-BaseUrl {
    if ($BaseOverride) { return $BaseOverride }
    if ($Version) { return "$RepoUrl/releases/download/$Version" }
    return "$RepoUrl/releases/latest/download"
}

function Get-ReleaseFile([string]$Base, [string]$Name, [string]$OutFile) {
    if ($BaseOverride) {
        if (-not (Test-Path -LiteralPath $Base -PathType Container)) {
            Exit-Install 'RUVI_INSTALL_BASE_URL must be an existing local directory'
        }
        Copy-Item -LiteralPath (Join-Path $Base $Name) -Destination $OutFile
        return
    }
    # Windows PowerShell 5.1 may not offer TLS 1.2 by default.
    [Net.ServicePointManager]::SecurityProtocol = `
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -UseBasicParsing -Uri "$Base/$Name" -OutFile $OutFile
}

function Assert-Checksum([string]$File, [string]$Name, [string]$SumsFile) {
    $expected = $null
    foreach ($line in Get-Content -LiteralPath $SumsFile) {
        $fields = $line -split '\s+', 2
        if ($fields.Count -eq 2 -and $fields[1].TrimStart('*') -eq $Name) {
            $expected = $fields[0]
        }
    }
    if (-not $expected) { Exit-Install "$ChecksumsFile has no line for $Name" }
    $actual = (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash
    if ($actual -ne $expected) {
        Exit-Install "SHA-256 mismatch for $Name (expected $expected, got $actual); nothing was installed"
    }
    Write-Host "Checked SHA-256 of $Name"
}

function Expand-GzipFile([string]$Source, [string]$Destination) {
    $in = [IO.File]::OpenRead($Source)
    try {
        $out = [IO.File]::Create($Destination)
        try {
            $gzip = New-Object IO.Compression.GZipStream($in, [IO.Compression.CompressionMode]::Decompress)
            try { $gzip.CopyTo($out) } finally { $gzip.Dispose() }
        } finally { $out.Dispose() }
    } finally { $in.Dispose() }
}

# Windows cannot overwrite a running executable but can rename it, so the
# old one moves aside first and is removed when it is no longer running.
function Install-Executable([string]$Staged, [string]$Target) {
    $old = "$Target.old"
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $Target) {
        Move-Item -LiteralPath $Target -Destination $old -Force
    }
    Move-Item -LiteralPath $Staged -Destination $Target -Force
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
}

function Show-PathHint([string]$InstallDir) {
    $wanted = $InstallDir.TrimEnd('\')
    foreach ($entry in ($env:Path -split ';')) {
        if ($entry.TrimEnd('\') -eq $wanted) { return }
    }
    Write-Host ''
    Write-Host "$InstallDir is not on your PATH. To add it for your user, run:"
    Write-Host "  [Environment]::SetEnvironmentVariable('Path', `"$InstallDir;`" + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')"
    Write-Host 'then open a new terminal.'
}

function Invoke-Uninstall([string]$InstallDir) {
    $target = Join-Path $InstallDir $ExeName
    if (Test-Path -LiteralPath $target) {
        Remove-Item -LiteralPath $target -Force
        Write-Host "Removed $target"
    } else {
        Write-Host "No $ExeName in $InstallDir"
    }
    Write-Host "Kept your config and data in $DataDir"
}

function Invoke-Install([string]$InstallDir) {
    Assert-Platform
    $base = Get-BaseUrl
    $work = Join-Path ([IO.Path]::GetTempPath()) ("ruvi-install-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $label = if ($Version) { $Version } else { 'latest' }
        Write-Host "Downloading $AssetName ($label)"
        $asset = Join-Path $work $AssetName
        $sums = Join-Path $work $ChecksumsFile
        Get-ReleaseFile $base $AssetName $asset
        Get-ReleaseFile $base $ChecksumsFile $sums
        Assert-Checksum $asset $AssetName $sums

        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
        $target = Join-Path $InstallDir $ExeName
        $staged = Join-Path $InstallDir ".$ExeName.new"
        Expand-GzipFile $asset $staged
        Install-Executable $staged $target
        Write-Host "Installed $target"
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }

    # Native stderr must not turn into a terminating error here.
    $ErrorActionPreference = 'Continue'
    $installed = & $target --version 2>&1
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { Exit-Install "$target was installed but does not run: $installed" }
    Write-Host $installed
    Show-PathHint $InstallDir
}

if ($Version -and $Version -notmatch $VersionPattern) {
    Exit-Install "-Version must look like v0.1.0, got: $Version"
}
$installDir = if ($Dir) { $Dir } else { $DefaultInstallDir }
if ($Uninstall) { Invoke-Uninstall $installDir } else { Invoke-Install $installDir }
