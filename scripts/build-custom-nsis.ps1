[CmdletBinding()]
param(
    [string]$RepoRoot,
    [ValidateSet('release', 'debug')]
    [string]$Configuration = 'release',
    [string]$CompilerLogPath,
    [string]$BootstrapperPath,
    [Parameter(Mandatory)][string]$StockEvidenceDirectory
)

$ErrorActionPreference = 'Stop'
if (-not $RepoRoot) {
    $RepoRoot = Split-Path -Parent $PSScriptRoot
}

$configPath = Join-Path $RepoRoot 'src-tauri/tauri.conf.json'
$config = Get-Content -Raw -Encoding UTF8 $configPath | ConvertFrom-Json
$version = [string]$config.version
$assetProduct = ([string]$config.productName).Trim() -replace '\s+', '.'

$targetRoot = Join-Path $RepoRoot "src-tauri/target/$Configuration"
$nsisRoot = Join-Path $targetRoot 'nsis/x64'
$bundleDir = Join-Path $targetRoot 'bundle/nsis'
$installer = Join-Path $nsisRoot 'installer.nsi'
$languageSource = Join-Path $RepoRoot 'src-tauri/installer/nsis'
$customLanguageNames = @('Azerbaijani', 'Kazakh', 'Kyrgyz', 'Maltese', 'Tajik', 'Turkmen')
# Standard languages without a bundled Tauri message file; the MUI_LANGUAGE line
# already exists in the generated NSIS script, we only add the string include.
$standardLanguageNames = @(
    'Belarusian',
    'Czech',
    'Danish',
    'Greek',
    'Estonian',
    'Finnish',
    'Irish',
    'Croatian',
    'Hungarian',
    'Armenian',
    'Georgian',
    'Lithuanian',
    'Latvian',
    'Romanian',
    'Slovak',
    'Slovenian',
    'Uzbek'
)
# Stock MUI files overwritten with translations that add the missing MULTIUSER strings.
$muiOverrideNames = @(
    'Bulgarian',
    'Greek',
    'Estonian',
    'Finnish',
    'Irish',
    'Croatian',
    'Hungarian',
    'Georgian',
    'Lithuanian',
    'Latvian',
    'Romanian',
    'Uzbek'
)
$overlapNames = @()
foreach ($name in $standardLanguageNames) {
    if ($customLanguageNames -contains $name) {
        $overlapNames += $name
    }
}
if ($overlapNames.Count -gt 0) {
    throw ("Language name overlap between standard and custom language lists: " + ($overlapNames -join ', ') + ". Duplicate !include directives would be generated.")
}

$seenNames = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
$messageLanguageNames = New-Object 'System.Collections.Generic.List[string]'
foreach ($name in ($standardLanguageNames + $customLanguageNames)) {
    if ($seenNames.Add($name)) {
        $messageLanguageNames.Add($name)
    }
}

if (-not (Test-Path $installer)) {
    throw "Tauri NSIS script not found: $installer"
}
if (-not (Test-Path $bundleDir)) {
    New-Item -ItemType Directory -Force -Path $bundleDir | Out-Null
}

function Resolve-NsisTools {
    $localTauri = Join-Path $env:LOCALAPPDATA 'tauri'

    # Tauri pins NSIS into versioned directories such as NSIS-3.13. Prefer the
    # highest version so the choice is deterministic, then fall back to the
    # unversioned NSIS directory and the target copy.
    $best = $null
    $bestVersion = $null
    $bestName = $null
    if (Test-Path -LiteralPath $localTauri) {
        foreach ($dir in (Get-ChildItem -LiteralPath $localTauri -Directory -Filter 'NSIS-*')) {
            if (-not (Test-Path -LiteralPath (Join-Path $dir.FullName 'makensis.exe'))) {
                continue
            }
            # Unparseable versions rank lowest (0.0) but remain usable.
            $version = [version]'0.0'
            if ($dir.Name -match '^NSIS-(\d+(?:\.\d+)+)') {
                $version = [version]$Matches[1]
            }
            if ($null -eq $bestVersion -or
                $version -gt $bestVersion -or
                ($version -eq $bestVersion -and [string]::CompareOrdinal($dir.Name, $bestName) -lt 0)) {
                $best = $dir.FullName
                $bestVersion = $version
                $bestName = $dir.Name
            }
        }
    }

    $candidates = @()
    if ($best) {
        $candidates += $best
    }
    $candidates += (Join-Path $localTauri 'NSIS')
    $candidates += (Join-Path $RepoRoot 'src-tauri/target/nsis')

    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath (Join-Path $candidate 'makensis.exe')) {
            Write-Host "Using NSIS tools from: $candidate"
            return $candidate
        }
    }

    throw 'makensis.exe was not found in the pinned Tauri tool directories.'
}

$toolSource = Resolve-NsisTools
# Copy the complete NSIS toolset into this build's private generated directory.
# Neither stock language assets nor tool cache files outside the build are overwritten.
$nsisDir = Join-Path $nsisRoot 'isolated-nsis-tools'
if (Test-Path -LiteralPath $nsisDir) { throw 'Isolated NSIS tools already exist; use a clean generated bundle.' }
Copy-Item -LiteralPath $toolSource -Destination $nsisDir -Recurse
if (-not (Test-Path -LiteralPath (Join-Path $nsisDir 'makensis.exe'))) { throw 'Isolated NSIS tool copy missing makensis.exe.' }
if (-not $CompilerLogPath) { $CompilerLogPath = Join-Path $nsisRoot 'custom-nsis.log' }
if (Test-Path -LiteralPath $CompilerLogPath) { throw 'Compiler evidence already exists.' }
$makensis = Join-Path $nsisDir 'makensis.exe'
$contribLanguages = Join-Path $nsisDir 'Contrib/Language files'

foreach ($name in $customLanguageNames) {
    $nlf = Join-Path $languageSource "nlf/$name.nlf"
    $mui = Join-Path $languageSource "mui/$name.nsh"
    $tauri = Join-Path $languageSource "tauri/$name.nsh"
    foreach ($required in @($nlf, $mui, $tauri)) {
        if (-not (Test-Path $required)) {
            throw "Localized NSIS asset not found: $required"
        }
    }

    # MUI_LANGUAGE reads the standard language definition from Contrib.
    Copy-Item -Force $nlf (Join-Path $contribLanguages "$name.nlf")
    Copy-Item -Force $mui (Join-Path $contribLanguages "$name.nsh")
    # Tauri's own message strings are included from the generated NSIS directory.
    Copy-Item -Force $tauri (Join-Path $nsisRoot "$name.nsh")
}

foreach ($name in $standardLanguageNames) {
    $tauri = Join-Path $languageSource "tauri/$name.nsh"
    if (-not (Test-Path $tauri)) {
        throw "Localized NSIS asset not found: $tauri"
    }
    Copy-Item -Force $tauri (Join-Path $nsisRoot "$name.nsh")
}

# Polish ships with the Tauri bundle but defines only 27 strings; replace it with
# the repository version (28). The generated script already includes it via the
# Tauri template, so only the file needs replacing.
$polish = Join-Path $languageSource 'tauri/Polish.nsh'
if (-not (Test-Path $polish)) {
    throw "Localized NSIS asset not found: $polish"
}
Copy-Item -Force $polish (Join-Path $nsisRoot 'Polish.nsh')

foreach ($name in $muiOverrideNames) {
    $override = Join-Path $languageSource "mui-overrides/$name.nsh"
    if (-not (Test-Path -LiteralPath $override)) {
        throw "MUI override not found: $override"
    }
    $contribTarget = Join-Path $contribLanguages "$name.nsh"
    if (-not (Test-Path -LiteralPath $contribTarget)) {
        throw "Stock Contrib MUI language file not found: $contribTarget"
    }
    # Overwrite the stock Contrib definition so MULTIUSER strings are present.
    Copy-Item -Force $override $contribTarget
}

# Tauri generates message files with a literal {{product_name}} token.
# Resolve all 35 copied/generated tables using the existing NSIS PRODUCTNAME
# define before the custom build. No unresolved template value may reach UI.
$allLanguageNames = @(
    'Belarusian', 'Bulgarian', 'Czech', 'Danish', 'German', 'Greek', 'English', 'Spanish',
    'Estonian', 'Finnish', 'French', 'Irish', 'Croatian', 'Hungarian', 'Armenian', 'Italian',
    'Georgian', 'Lithuanian', 'Latvian', 'Dutch', 'Polish', 'Portuguese', 'Romanian', 'Russian',
    'Slovak', 'Slovenian', 'Swedish', 'Ukrainian', 'Uzbek'
) + $customLanguageNames
foreach ($name in $allLanguageNames) {
    $messagePath = Join-Path $nsisRoot "$name.nsh"
    $messageBytes = [IO.File]::ReadAllBytes($messagePath)
    $messageBom = $messageBytes.Length -ge 3 -and $messageBytes[0] -eq 239 -and $messageBytes[1] -eq 187 -and $messageBytes[2] -eq 191
    $messageText = Get-Content -LiteralPath $messagePath -Raw -Encoding UTF8
    $resolvedText = $messageText.Replace('{{product_name}}', '${PRODUCTNAME}')
    if ($resolvedText -match '\{\{[^}]+\}\}') { throw "Unresolved product-message template for $name" }
    if ($resolvedText -cne $messageText) {
        [IO.File]::WriteAllText($messagePath, $resolvedText, [Text.UTF8Encoding]::new($messageBom))
    }
}

$content = Get-Content -Raw -Encoding UTF8 $installer
if ($BootstrapperPath) {
    $expectedBootstrapper = Join-Path $nsisRoot 'MicrosoftEdgeWebview2Setup.exe'
    if ([IO.Path]::GetFullPath($BootstrapperPath) -ine [IO.Path]::GetFullPath($expectedBootstrapper) -or -not (Test-Path -LiteralPath $BootstrapperPath)) {
        throw 'Bootstrapper must be the verified private copy in the generated NSIS directory.'
    }
    $pattern = '(?m)^!define WEBVIEW2BOOTSTRAPPERPATH "[^"\r\n]+"'
    if ([regex]::Matches($content, $pattern).Count -ne 1) { throw 'Unexpected generated bootstrapper define.' }
    $content = [regex]::Replace($content, $pattern, [System.Text.RegularExpressions.MatchEvaluator]{param($match) "!define WEBVIEW2BOOTSTRAPPERPATH `"$BootstrapperPath`""})
}
$installerBytes = [System.IO.File]::ReadAllBytes($installer)
$installerHasBom =
    $installerBytes.Length -ge 3 -and
    $installerBytes[0] -eq 0xEF -and
    $installerBytes[1] -eq 0xBB -and
    $installerBytes[2] -eq 0xBF
$marker = '!insertmacro MUI_RESERVEFILE_LANGDLL'
if (-not $content.Contains($marker)) {
    throw "NSIS language reservation marker not found in $installer"
}
if ($content -match '!insertmacro MUI_LANGUAGE "Azerbaijani"') {
    throw 'The generated NSIS script already contains custom languages; rebuild the Tauri NSIS bundle.'
}

$customLanguageBlocks = ($customLanguageNames | ForEach-Object {
    "!insertmacro MUI_LANGUAGE `"$_`"`r`nLangString choowHowToInstall 0 `"`""
}) -join "`r`n"
# Recent Tauri templates already include the stock message files. Reuse an
# existing include exactly once; append only a missing include (custom or older
# Tauri stock). Refuse a duplicate or an unexpected path for the same language.
$existingIncludes = [regex]::Matches($content, '(?mi)^[ \t]*!include[ \t]+(?:"([^"\r\n]+)"|([^ \t\r\n]+))')
$missingMessageIncludes = foreach ($name in $messageLanguageNames) {
    $expectedName = "$name.nsh"
    $expectedPath = Join-Path $nsisRoot $expectedName
    $matching = @($existingIncludes | ForEach-Object {
        $includePath = if ($_.Groups[1].Success) { $_.Groups[1].Value } else { $_.Groups[2].Value }
        if ([IO.Path]::GetFileName($includePath) -ieq $expectedName) { $includePath }
    })
    if ($matching.Count -gt 1) { throw "Duplicate generated message include: $expectedName" }
    if ($matching.Count -eq 1) {
        $resolved = if ([IO.Path]::IsPathRooted($matching[0])) { [IO.Path]::GetFullPath($matching[0]) } else { [IO.Path]::GetFullPath((Join-Path $nsisRoot $matching[0])) }
        if ($resolved -ine [IO.Path]::GetFullPath($expectedPath)) { throw "Unexpected generated message include: $($matching[0])" }
    } else {
        "!include `"$expectedPath`""
    }
}
$messageIncludes = $missingMessageIncludes -join "`r`n"

# Bulgarian stock messages also define the five MULTIUSER strings supplied by
# the localized MUI override. Drop only exact byte-equivalent string values
# from the generated message file; any disagreement must fail the build.
$bulgarian = Join-Path $nsisRoot 'Bulgarian.nsh'
$override = Join-Path $languageSource 'mui-overrides/Bulgarian.nsh'
$bulgarianBytes = [IO.File]::ReadAllBytes($bulgarian)
$bulgarianBom = $bulgarianBytes.Length -ge 3 -and $bulgarianBytes[0] -eq 239 -and $bulgarianBytes[1] -eq 187 -and $bulgarianBytes[2] -eq 191
$bulgarianText = Get-Content -LiteralPath $bulgarian -Raw -Encoding UTF8
$overrideText = Get-Content -LiteralPath $override -Raw -Encoding UTF8
$duplicatePattern = '(?m)^LangString[ \t]+(MULTIUSER_\w+)[ \t]+\$\{LANG_BULGARIAN\}[ \t]+([^\r\n]+)\r?\n?'
$duplicates = [regex]::Matches($bulgarianText, $duplicatePattern)
foreach ($duplicate in $duplicates) {
    $key = $duplicate.Groups[1].Value
    $expected = $duplicate.Groups[2].Value
    $pattern = '(?m)^[ \t]*\$\{LangFileString\}[ \t]+' + [regex]::Escape($key) + '[ \t]+([^\r\n]+)$'
    $definition = [regex]::Matches($overrideText, $pattern)
    if ($definition.Count -ne 1 -or $definition[0].Groups[1].Value.TrimEnd("`r") -cne $expected) {
        throw "Conflicting Bulgarian MULTIUSER string: $key"
    }
}
if ($duplicates.Count -gt 0) {
    $deduplicated = [regex]::Replace($bulgarianText, $duplicatePattern, '')
    [IO.File]::WriteAllText($bulgarian, $deduplicated, [Text.UTF8Encoding]::new($bulgarianBom))
}

$patched = $content.Replace(
    $marker,
    "$customLanguageBlocks`r`n$marker`r`n$messageIncludes"
)

foreach ($name in $customLanguageNames) {
    if (-not $patched.Contains("!insertmacro MUI_LANGUAGE `"$name`"")) {
        throw "Failed to add MUI_LANGUAGE for $name to the NSIS script."
    }
}
foreach ($name in $messageLanguageNames) {
    $includeMatches = [regex]::Matches($patched, '(?mi)^[ \t]*!include[ \t]+(?:"([^"\r\n]+)"|([^ \t\r\n]+))')
    $count = @($includeMatches | Where-Object {
        $includePath = if ($_.Groups[1].Success) { $_.Groups[1].Value } else { $_.Groups[2].Value }
        [IO.Path]::GetFileName($includePath) -ieq "$name.nsh"
    }).Count
    if ($count -ne 1) { throw "Expected exactly one Tauri strings include for $name; got $count." }
}

$output = Join-Path $bundleDir "${assetProduct}_${version}_x64-setup.exe"
$outfilePattern = '(?m)^!define\s+OUTFILE\s+"[^"]+"'
if ($patched -notmatch $outfilePattern) {
    throw "OUTFILE definition not found in $installer"
}
$patched = [regex]::Replace(
    $patched,
    $outfilePattern,
    "!define OUTFILE `"$output`""
)

$patchedPath = Join-Path $nsisRoot 'installer-with-custom-languages.nsi'
[System.IO.File]::WriteAllText(
    $patchedPath,
    $patched,
    (New-Object System.Text.UTF8Encoding($installerHasBom))
)

# All 35 languages define chooseHowToInstall. Drop Tauri's legacy misspelled
# choowHowToInstall fallback read from the generated reinstall page.
$reinstallNsh = Join-Path $nsisRoot 'pages/reinstall.nsh'
if (-not (Test-Path -LiteralPath $reinstallNsh)) {
    throw "Expected NSIS page not found: $reinstallNsh"
}

$reinstallBytes = [System.IO.File]::ReadAllBytes($reinstallNsh)
$hasBom = ($reinstallBytes.Length -ge 3 -and
           $reinstallBytes[0] -eq 0xEF -and
           $reinstallBytes[1] -eq 0xBB -and
           $reinstallBytes[2] -eq 0xBF)

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$reinstallText = $utf8NoBom.GetString($reinstallBytes)
if ($hasBom) {
    # Strip the U+FEFF that GetString leaves behind so it is not written twice.
    $reinstallText = $reinstallText.Substring(1)
}

$fallbackPattern = '(?m)^[ \t]*\$\{IfThen\}[ \t]+\$ChooseHowToInstallText[ \t]*==[ \t]*""[ \t]*\$\{\|\}[ \t]*StrCpy[ \t]+\$ChooseHowToInstallText[ \t]*"\$\(choowHowToInstall\)"[ \t]*\$\{\|\}[ \t]*\r?\n?'

$found = [regex]::Matches($reinstallText, $fallbackPattern)
$codeReference = '"$(choowHowToInstall)"'

if ($found.Count -gt 1) {
    throw "Expected at most one choowHowToInstall fallback line in $reinstallNsh, found $($found.Count)."
}

if ($found.Count -eq 1) {
    $lineCountBefore = ($reinstallText -split "\r\n|\r|\n").Count
    $reinstallText = [regex]::Replace($reinstallText, $fallbackPattern, '')
    $lineCountAfter = ($reinstallText -split "\r\n|\r|\n").Count
    if (($lineCountBefore - $lineCountAfter) -ne 1) {
        throw "Fallback removal changed the line count by more than one line in $reinstallNsh."
    }
}
elseif ($reinstallText.Contains($codeReference)) {
    throw ('No choowHowToInstall fallback line found in ' + $reinstallNsh + ', but the "$(choowHowToInstall)" code reference is still present.')
}

# Comments may still mention the identifier; only the code reference must be gone.
if ($reinstallText.Contains($codeReference)) {
    throw 'The "$(choowHowToInstall)" code reference is still present after removal.'
}
if (-not $reinstallText.Contains('StrCpy $ChooseHowToInstallText "$(chooseHowToInstall)"')) {
    throw 'The chooseHowToInstall line was removed or altered.'
}

$outBytes = $utf8NoBom.GetBytes($reinstallText)
if ($hasBom) {
    $outBytes = [byte[]](0xEF, 0xBB, 0xBF) + $outBytes
}
[System.IO.File]::WriteAllBytes($reinstallNsh, $outBytes)

Push-Location $nsisRoot
$previousErrorActionPreference = $ErrorActionPreference
$previousNsisDir = $env:NSISDIR
try {
    $env:NSISDIR = $nsisDir
    $ErrorActionPreference = 'Continue'
    $makensisOutput = @(& $makensis /V2 '/INPUTCHARSET' 'UTF8' $patchedPath 2>&1)
    $makensisExitCode = $LASTEXITCODE
    [IO.File]::WriteAllLines($CompilerLogPath, [string[]]@($makensisOutput | ForEach-Object { [string]$_ }), [Text.UTF8Encoding]::new($false))

    foreach ($line in $makensisOutput) {
        Write-Host ([string]$line)
    }

    if ($makensisExitCode -ne 0) {
        throw "makensis failed (exit code $makensisExitCode)."
    }

    $fatalPatterns = @(
        'is not set in language table',
        'is missing, using fallback',
        'warning 6040',
        'warning 6030',
        'set multiple times for'
    )
    $offendingLines = @()
    foreach ($line in $makensisOutput) {
        $text = [string]$line
        foreach ($pattern in $fatalPatterns) {
            if ($text -like "*$pattern*") {
                $offendingLines += $text
                break
            }
        }
    }
    if ($offendingLines.Count -gt 0) {
        throw ("makensis reported localization problems:`r`n" + ($offendingLines -join "`r`n"))
    }
}
finally {
    $env:NSISDIR = $previousNsisDir
    $ErrorActionPreference = $previousErrorActionPreference
    Pop-Location
}

if (-not (Test-Path $output)) {
    throw "NSIS installer was not produced: $output"
}
# Retain the intermediate stock Tauri setup outside the release stage.
# Only the final 35-language setup is eligible for publication.
$stockSetups = @(Get-ChildItem -LiteralPath $bundleDir -Filter '*_x64-setup.exe' -File |
    Where-Object { $_.FullName -ne $output })
if ($stockSetups.Count -ne 1) { throw 'Expected exactly one intermediate stock setup.' }
$stockDestination = Join-Path $StockEvidenceDirectory $stockSetups[0].Name
if (Test-Path -LiteralPath $stockDestination) { throw 'Stock setup evidence already exists.' }
Move-Item -LiteralPath $stockSetups[0].FullName -Destination $stockDestination
Write-Host "Built NSIS with 35 languages -> $output"
