param([string]$SbomPath)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
$oldTemp = $env:TEMP
$oldTmp = $env:TMP
$oldTarget = $env:CARGO_TARGET_DIR
$pristine = $null
try {
    & node scripts/check-version.mjs
    $version = (Get-Content package.json -Raw | ConvertFrom-Json).version
    $locks = @('package-lock.json', 'src-tauri/Cargo.lock')
    $lockHashes = @{}
    foreach ($lock in $locks) { $lockHashes[$lock] = (Get-FileHash -LiteralPath $lock).Hash }
    $target = Join-Path $root 'src-tauri/target'
    $env:CARGO_TARGET_DIR = $target
    $release = Join-Path $target 'release'
    $app = Join-Path $release 'kmaruda-phonebook.exe'
    $bundle = Join-Path $release 'bundle'
    $nsis = Join-Path $bundle "nsis/KMAruda PhoneBook_${version}_x64-setup.exe"
    $msi = Join-Path $bundle "msi/KMAruda PhoneBook_${version}_x64_ru-RU.msi"
    $output = Join-Path $root 'artifacts/release'
    if ((Test-Path -LiteralPath $output) -or (Test-Path -LiteralPath $nsis) -or (Test-Path -LiteralPath $msi)) {
        throw 'Release output already exists; use a clean checkout.'
    }
    $scratch = Join-Path $env:RUNNER_TEMP "phonebook-release-$version"
    if (Test-Path -LiteralPath $scratch) { throw 'Release scratch directory already exists.' }
    New-Item -ItemType Directory -Path $scratch, $output | Out-Null
    $env:TEMP = $scratch
    $env:TMP = $scratch

    # Build exactly once from the locked graph. Tauri changes the EXE's bundle
    # marker while packaging installers, so save its standalone form first.
    & node node_modules/@tauri-apps/cli/tauri.js build --no-bundle -- --locked
    if (-not (Test-Path -LiteralPath $app)) { throw 'Missing standalone executable.' }
    if ((Get-Item -LiteralPath $app).VersionInfo.FileVersion -ne $version) { throw 'Executable version mismatch.' }
    $pristine = Join-Path $scratch 'KMAruda.PhoneBook.exe'
    Copy-Item -LiteralPath $app -Destination $pristine
    $appHash = (Get-FileHash -LiteralPath $pristine).Hash
    $portable = Join-Path $output "KMAruda.PhoneBook_${version}_windows-x64_portable.zip"
    Compress-Archive -LiteralPath $pristine -DestinationPath $portable
    $symbols = Join-Path $release 'kmaruda_phonebook.pdb'
    if (Test-Path -LiteralPath $symbols) {
        $symbolFile = Join-Path $scratch 'KMAruda.PhoneBook.pdb'
        Copy-Item -LiteralPath $symbols -Destination $symbolFile
        Compress-Archive -LiteralPath $symbolFile -DestinationPath (Join-Path $output "KMAruda.PhoneBook_${version}_windows-x64_symbols.zip")
    }

    & node node_modules/@tauri-apps/cli/tauri.js bundle --bundles nsis
    Copy-Item -LiteralPath $pristine -Destination $app -Force
    if ((Get-FileHash -LiteralPath $app).Hash -ne $appHash) { throw 'Standalone executable restore failed.' }
    & node node_modules/@tauri-apps/cli/tauri.js bundle --bundles msi
    Copy-Item -LiteralPath $pristine -Destination $app -Force
    if ((Get-FileHash -LiteralPath $app).Hash -ne $appHash) { throw 'Standalone executable restore failed.' }
    if ((Get-Item -LiteralPath $nsis).VersionInfo.FileVersion -ne $version) { throw 'NSIS version mismatch.' }

    # Read MSI metadata without running an installer.
    $installer = New-Object -ComObject WindowsInstaller.Installer
    # Request a read-only database with an explicitly typed COM I4 mode.
    $database = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, [object[]]@([string]$msi, [int]0))
    $view = $database.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $database, @('SELECT `Value` FROM `Property` WHERE `Property` = ''ProductVersion'''))
    [void]$view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null)
    $record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)
    $msiVersion = $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, [object[]]@([int]1))
    if ($msiVersion -ne $version) { throw 'MSI ProductVersion mismatch.' }

    foreach ($file in @($pristine, $nsis, $msi)) {
        $signature = Get-AuthenticodeSignature -LiteralPath $file
        Write-Output "Artifact: $(Split-Path $file -Leaf); Authenticode: $($signature.Status)"
        # The existing unsigned policy is explicit; a damaged signature is not unsigned.
        if ($signature.Status -notin @('Valid', 'NotSigned')) { throw "Invalid artifact signature: $file" }
    }
    Copy-Item -LiteralPath $nsis -Destination (Join-Path $output "KMAruda.PhoneBook_${version}_x64-setup.exe")
    Copy-Item -LiteralPath $msi -Destination (Join-Path $output "KMAruda.PhoneBook_${version}_x64_ru-RU.msi")
    if ($SbomPath) {
        Copy-Item -LiteralPath $SbomPath -Destination (Join-Path $output 'npm.cdx.json')
    }
    foreach ($lock in $locks) {
        if ((Get-FileHash -LiteralPath $lock).Hash -ne $lockHashes[$lock]) { throw "Build changed lockfile: $lock" }
    }
    & node scripts/check-version.mjs
    $files = Get-ChildItem -LiteralPath $output -File | Sort-Object Name
    $lines = foreach ($file in $files) {
        "$((Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())  $($file.Name)"
    }
    $lines | Set-Content -Encoding ascii (Join-Path $output 'SHA256SUMS-windows-x64.txt')
    ./scripts/verify-release-assets.ps1 -Directory $output -Version $version -RequireSbom:([bool]$SbomPath)
    $lines
} finally {
    if ($pristine -and (Test-Path -LiteralPath $pristine)) {
        Copy-Item -LiteralPath $pristine -Destination $app -Force
    }
    $env:TEMP = $oldTemp
    $env:TMP = $oldTmp
    $env:CARGO_TARGET_DIR = $oldTarget
    Pop-Location
}
