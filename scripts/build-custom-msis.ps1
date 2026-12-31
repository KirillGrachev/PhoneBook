[CmdletBinding()]
param(
    [string]$RepoRoot,
    [ValidateSet('release', 'debug')]
    [string]$Configuration = 'release'
)

$ErrorActionPreference = 'Stop'
if (-not $RepoRoot) {
    $RepoRoot = Split-Path -Parent $PSScriptRoot
}

$configPath = Join-Path $RepoRoot 'src-tauri/tauri.conf.json'
$config = Get-Content -Raw -Encoding UTF8 $configPath | ConvertFrom-Json
$version = [string]$config.version
# Tauri replaces whitespace in the product name with dots in bundle file names.
$assetProduct = ([string]$config.productName).Trim() -replace '\s+', '.'

$targetRoot = Join-Path $RepoRoot "src-tauri/target/$Configuration"
$wixRoot = Join-Path $targetRoot 'wix/x64'
$wixobj = Join-Path $wixRoot 'main.wixobj'
$bundleDir = Join-Path $targetRoot 'bundle/msi'
$wxlDir = Join-Path $RepoRoot 'src-tauri/installer/wixui'

if (-not (Test-Path $wixobj)) {
    throw "Tauri WiX object not found: $wixobj. Build the MSI bundle first."
}
if (-not (Test-Path $bundleDir)) {
    New-Item -ItemType Directory -Force -Path $bundleDir | Out-Null
}

function Resolve-WixTools {
    $localTauri = Join-Path $env:LOCALAPPDATA 'tauri'
    $candidates = @(
        (Join-Path $localTauri 'WixTools-3.14.1'),
        (Join-Path $localTauri 'WixTools314'),
        (Join-Path $localTauri 'WixTools/3.14.1'),
        (Join-Path $RepoRoot 'src-tauri/target/wix-tools-3.14.1')
    )

    foreach ($candidate in $candidates) {
        if (Test-Path (Join-Path $candidate 'light.exe')) {
            return $candidate
        }
    }

    throw 'WiX light.exe was not found in the pinned Tauri tool directories.'
}

$wixDir = Resolve-WixTools
$light = Join-Path $wixDir 'light.exe'
$wixUi = Join-Path $wixDir 'WixUIExtension.dll'
$wixUtil = Join-Path $wixDir 'WixUtilExtension.dll'
foreach ($required in @($light, $wixUi, $wixUtil)) {
    if (-not (Test-Path $required)) {
        throw "Required WiX file not found: $required"
    }
}

$locales = @(
    'az-AZ', 'be-BY', 'ga-IE', 'hy-AM', 'ka-GE', 'kk-KZ',
    'ky-KG', 'mt-MT', 'tg-TJ', 'tk-TM', 'uz-UZ'
)

$asciiTemp = (Resolve-Path -LiteralPath $env:TEMP).Path
if ($asciiTemp -match '[^\x00-\x7F]') { throw 'WiX requires an ASCII-only scratch path.' }

$previousTemp = $env:TEMP
$previousTmp = $env:TMP
$built = @()

try {
    # WiX tools can fail on non-ASCII temp paths (LGHT0001); use an ASCII path.
    $env:TEMP = $asciiTemp
    $env:TMP = $asciiTemp

    foreach ($locale in $locales) {
        $wxl = Join-Path $wxlDir "$locale.wxl"
        if (-not (Test-Path $wxl)) {
            throw "Localized WiX source not found: $wxl"
        }

        $output = Join-Path $bundleDir "${assetProduct}_${version}_x64_$locale.msi"
        if (Test-Path $output) {
            throw "Custom MSI already exists: $output"
        }

        $lightArgs = @(
            '-nologo',
            '-out', $output,
            '-loc', $wxl,
            "-cultures:$locale",
            '-ext', $wixUi,
            '-ext', $wixUtil
        )
        # These LCIDs are accepted by the MSI runtime but rejected by WiX ICE24.
        if ($locale -in @('ky-KG', 'tk-TM', 'uz-UZ')) {
            $lightArgs += '-sice:ICE24'
        }
        $lightArgs += $wixobj

        & $light @lightArgs
        if ($LASTEXITCODE -ne 0) {
            throw "light.exe failed for $locale (exit code $LASTEXITCODE)."
        }
        if (-not (Test-Path $output)) {
            throw "MSI was not produced for ${locale}: $output"
        }
        $built += $output
        Write-Host "Built $locale -> $output"
    }
}
finally {
    $env:TEMP = $previousTemp
    $env:TMP = $previousTmp
}

# Unified uses exactly the English MSI bytes. PhoneBook application UI is
# still Russian/English; installer language does not add application locales.
$unifiedSources = @(Get-ChildItem -LiteralPath $bundleDir -Filter "*_${version}_x64_en-US.msi" -File)
if ($unifiedSources.Count -ne 1) { throw "Expected exactly one English MSI in $bundleDir" }
$unifiedSource = $unifiedSources[0]
$unifiedOutput = Join-Path $bundleDir "${assetProduct}_${version}_x64_unified.msi"
if (Test-Path -LiteralPath $unifiedOutput) { throw "Unified MSI already exists: $unifiedOutput" }
Copy-Item -LiteralPath $unifiedSource.FullName -Destination $unifiedOutput
if (-not (Test-Path $unifiedOutput)) {
    throw "Unified MSI was not produced: $unifiedOutput"
}
$built += $unifiedOutput

function ConvertTo-ReleaseAssetName([string]$Name) {
    return ($Name.Trim() -replace '[^a-zA-Z0-9_-]', '.' -replace '\.\.', '.')
}

# GitHub release assets normalize spaces to dots. Apply the same naming to
# the Tauri MSIs so local output and the release checksum names match.
foreach ($file in @(Get-ChildItem -Path $bundleDir -Filter '*.msi' -File)) {
    $assetName = ConvertTo-ReleaseAssetName $file.Name
    if ($assetName -ne $file.Name) {
        Rename-Item -Path $file.FullName -NewName $assetName
    }
}

Write-Host "Built $($built.Count) custom/unified MSI files."
$built | ForEach-Object { Write-Host "  $_" }
