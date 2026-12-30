param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][string]$Version,
    [switch]$RequireSbom,
    [object[]]$Uploaded
)

$ErrorActionPreference = 'Stop'
$checksumName = 'SHA256SUMS-windows-x64.txt'
$required = @(
    "KMAruda.PhoneBook_${Version}_x64-setup.exe",
    "KMAruda.PhoneBook_${Version}_x64_ru-RU.msi",
    "KMAruda.PhoneBook_${Version}_windows-x64_portable.zip",
    $checksumName
)
if ($RequireSbom) { $required += 'npm.cdx.json' }
$allowed = $required + @("KMAruda.PhoneBook_${Version}_windows-x64_symbols.zip")
$files = @(Get-ChildItem -LiteralPath $Directory -File | Sort-Object Name)
foreach ($name in $required) {
    if ($name -cnotin $files.Name) { throw "Missing release artifact: $name" }
}
foreach ($file in $files) {
    if ($file.Name -cnotin $allowed -or $file.Length -le 0) { throw "Unexpected or empty release artifact: $($file.Name)" }
}
$expected = @(foreach ($file in $files) {
    if ($file.Name -cne $checksumName) {
        "$((Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())  $($file.Name)"
    }
})
$checksums = @(Get-Content -LiteralPath (Join-Path $Directory $checksumName))
if ($checksums.Count -ne $expected.Count -or (Compare-Object $checksums $expected -CaseSensitive)) {
    throw 'Release checksum file does not describe the exact staged assets.'
}

# When supplied, verify GitHub's reported digest rather than a local-only hash.
# A missing digest or an incomplete, renamed or altered upload fails closed.
if ($PSBoundParameters.ContainsKey('Uploaded')) {
    if (@($Uploaded).Count -ne $files.Count) { throw 'Unexpected uploaded asset count' }
    foreach ($file in $files) {
        $asset = @($Uploaded | Where-Object { $_.name -ceq $file.Name })
        $digest = "sha256:$((Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())"
        if ($asset.Count -ne 1 -or $asset[0].size -ne $file.Length -or $asset[0].digest -cne $digest -or $asset[0].state -ne 'uploaded') {
            throw "Uploaded asset verification failed: $($file.Name)"
        }
    }
}
