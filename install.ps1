<#
.SYNOPSIS
  1-line Windows installer for agy-mem (downloads latest GitHub Release binary, verifies SHA-256, runs `agy-mem.exe install`).
.EXAMPLE
  irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1 | iex
.EXAMPLE
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1))) -NoMcp
.EXAMPLE
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1))) -ReplaceNode -Lazy
#>
param(
  [string]$Version = 'latest',
  [switch]$ReplaceNode,
  [switch]$NoMcp,
  [switch]$Lazy
)

$ErrorActionPreference = 'Stop'
$repo = 'VRVirtuosos/agy-mem'
$asset = 'agy-mem-windows-x64.exe'
$baseUrl = if ($Version -eq 'latest') {
  "https://github.com/$repo/releases/latest/download"
} else {
  "https://github.com/$repo/releases/download/$Version"
}

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("agy-mem-install-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null

try {
  $exePath = Join-Path $tmpDir 'agy-mem.exe'
  $sumsPath = Join-Path $tmpDir 'SHA256SUMS.txt'

  Write-Host "Downloading $asset from $baseUrl ..."
  Invoke-WebRequest -Uri "$baseUrl/$asset" -OutFile $exePath -UseBasicParsing
  Invoke-WebRequest -Uri "$baseUrl/SHA256SUMS.txt" -OutFile $sumsPath -UseBasicParsing

  $expectedHash = $null
  foreach ($line in (Get-Content $sumsPath)) {
    $tokens = $line.Trim() -split '\s+'
    if ($tokens.Length -ge 2) {
      $candHash = $tokens[0].ToLowerInvariant()
      $candFile = $tokens[1].TrimStart('*')
      if ($candFile -eq $asset -and $candHash -match '^[0-9a-f]{64}$') {
        $expectedHash = $candHash
        break
      }
    }
  }
  if (-not $expectedHash) {
    throw "Could not find valid 64-hex SHA-256 checksum for $asset in SHA256SUMS.txt"
  }
  $actualHash = (Get-FileHash -Path $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actualHash -ne $expectedHash) {
    throw "SHA-256 mismatch for $asset! Expected $expectedHash, got $actualHash"
  }
  Write-Host "SHA-256 verified: $actualHash"

  $installArgs = @('install')
  if ($ReplaceNode) { $installArgs += '--replace-node' }
  if ($NoMcp) { $installArgs += '--no-mcp' }
  if ($Lazy) { $installArgs += '--lazy' }
  & $exePath @installArgs
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
  Remove-Item -Path $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
