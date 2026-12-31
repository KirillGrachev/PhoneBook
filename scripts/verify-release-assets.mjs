import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

export const msiLanguages = Object.freeze({
  'bg-BG': 1026,
  'cs-CZ': 1029,
  'da-DK': 1030,
  'de-DE': 1031,
  'el-GR': 1032,
  'en-US': 1033,
  'es-ES': 3082,
  'et-EE': 1061,
  'fi-FI': 1035,
  'fr-FR': 1036,
  'hr-HR': 1050,
  'hu-HU': 1038,
  'it-IT': 1040,
  'lt-LT': 1063,
  'lv-LV': 1062,
  'nl-NL': 1043,
  'pl-PL': 1045,
  'pt-PT': 2070,
  'ro-RO': 1048,
  'ru-RU': 1049,
  'sk-SK': 1051,
  'sl-SI': 1060,
  'sv-SE': 1053,
  'uk-UA': 1058,
  'az-AZ': 1068,
  'be-BY': 1059,
  'ga-IE': 2108,
  'hy-AM': 1067,
  'ka-GE': 1079,
  'kk-KZ': 1087,
  'ky-KG': 1088,
  'mt-MT': 1082,
  'tg-TJ': 1064,
  'tk-TM': 1090,
  'uz-UZ': 1091,
});
export const nsisLanguages = Object.freeze([
  'Belarusian',
  'Bulgarian',
  'Czech',
  'Danish',
  'German',
  'Greek',
  'English',
  'Spanish',
  'Estonian',
  'Finnish',
  'French',
  'Irish',
  'Croatian',
  'Hungarian',
  'Armenian',
  'Italian',
  'Georgian',
  'Lithuanian',
  'Latvian',
  'Dutch',
  'Polish',
  'Portuguese',
  'Romanian',
  'Russian',
  'Slovak',
  'Slovenian',
  'Swedish',
  'Ukrainian',
  'Uzbek',
  'Azerbaijani',
  'Kazakh',
  'Kyrgyz',
  'Maltese',
  'Tajik',
  'Turkmen',
]);
const checksumName = 'SHA256SUMS-windows-x64.txt';
const shaPattern = /^[a-f0-9]{64}$/;
function exactSet(actual, expected, label) {
  if (
    actual.length !== expected.length ||
    new Set(actual).size !== actual.length ||
    actual.some((value) => !expected.includes(value))
  )
    throw new Error(label + ': unexpected, missing or duplicate entries');
}
export function namesForVersion(version) {
  if (typeof version !== 'string' || !/^\d+\.\d+\.\d+$/.test(version)) throw new Error('invalid version');
  const base = 'KMAruda.PhoneBook_' + version;
  const msi = Object.fromEntries(
    [...Object.entries(msiLanguages), ['unified', 1033]].map(([locale, id]) => [base + '_x64_' + locale + '.msi', id]),
  );
  return {
    msi,
    en: base + '_x64_en-US.msi',
    unified: base + '_x64_unified.msi',
    setup: base + '_x64-setup.exe',
    portable: base + '_windows-x64_portable.zip',
    symbols: base + '_windows-x64_symbols.zip',
    sbom: 'npm.cdx.json',
    checksums: checksumName,
  };
}
export function assertLanguageSources(config, patchedScript, compilerLog) {
  const wix = config.bundle.windows.wix;
  if (!wix.language || Array.isArray(wix.language) || typeof wix.language !== 'object')
    throw new Error('localized MSI config must map each stock locale to WXL');
  exactSet(Object.keys(wix.language), Object.keys(msiLanguages).slice(0, 24), 'stock MSI config');
  for (const [locale, options] of Object.entries(wix.language)) {
    if (options.localePath !== 'installer/wixui/' + locale + '.wxl')
      throw new Error('unexpected WXL source: ' + locale);
  }
  if (wix.upgradeCode?.toLowerCase() !== '3886cc2b-c1d3-5c71-99f2-f896dba7eeb2')
    throw new Error('MSI UpgradeCode changed');
  exactSet(config.bundle.windows.nsis.languages, nsisLanguages.slice(0, 29), 'stock NSIS config');
  if (config.bundle.windows.nsis.displayLanguageSelector !== true) throw new Error('NSIS language selector disabled');
  const names = [...patchedScript.matchAll(/^\s*!insertmacro MUI_LANGUAGE "([^"]+)"\s*$/gm)].map((match) => match[1]);
  exactSet(names, nsisLanguages, 'generated NSIS language directives');
  const includes = [...patchedScript.matchAll(/^\s*!include\s+(?:"([^"\r\n]+)"|([^\s]+))\s*$/gm)]
    .map((match) => (match[1] ?? match[2]).split(/[\\/]/).at(-1))
    .filter((name) => nsisLanguages.some((language) => name === language + '.nsh'));
  exactSet(
    includes,
    nsisLanguages.map((language) => language + '.nsh'),
    'generated NSIS message includes',
  );
  if (
    /is not set in language table|is missing, using fallback|warning 6040|warning 6030|set multiple times for/i.test(
      compilerLog,
    )
  )
    throw new Error('NSIS localization warning');
}
export function assertStage(version, files, checksumText, metadata, uploaded) {
  const required = namesForVersion(version);
  const expected = [
    ...Object.keys(required.msi),
    required.setup,
    required.portable,
    required.symbols,
    required.sbom,
    required.checksums,
  ];
  exactSet(
    files.map((file) => file.name),
    expected,
    'release assets',
  );
  for (const file of files) {
    if (!Number.isSafeInteger(file.size) || file.size <= 0 || !shaPattern.test(file.sha256))
      throw new Error('invalid file metadata: ' + file.name);
  }
  const byName = new Map(files.map((file) => [file.name, file]));
  const lines = checksumText.trim().split(/\r?\n/);
  const expectedLines = files
    .filter((file) => file.name !== checksumName)
    .map((file) => file.sha256 + '  ' + file.name);
  exactSet(lines, expectedLines, 'checksum file');
  if (byName.get(required.en).sha256 !== byName.get(required.unified).sha256)
    throw new Error('unified MSI must be a byte-identical English MSI');

  const expectedBinaryMetadata = [...Object.keys(required.msi), required.setup, required.portable];
  exactSet(
    metadata.map((entry) => entry.name),
    expectedBinaryMetadata,
    'binary metadata',
  );
  for (const entry of metadata) {
    if (entry.sha256 !== byName.get(entry.name).sha256 || entry.version !== version)
      throw new Error('stale or wrong-version binary metadata: ' + entry.name);
    if (!['Valid', 'NotSigned'].includes(entry.signature)) throw new Error('invalid binary signature: ' + entry.name);
    if (entry.name in required.msi) {
      if (entry.language !== required.msi[entry.name]) throw new Error('MSI ProductLanguage mismatch: ' + entry.name);
      if (
        entry.productName !== 'KMAruda PhoneBook' ||
        entry.upgradeCode?.toUpperCase() !== '{3886CC2B-C1D3-5C71-99F2-F896DBA7EEB2}' ||
        entry.crossLanguageUpgrade !== true
      )
        throw new Error('MSI product or language-upgrade identity mismatch: ' + entry.name);
      if (
        !entry.launchText ||
        entry.launchText !== entry.expectedLaunchText ||
        (entry.language !== 1033 && entry.launchText === 'Launch KMAruda PhoneBook')
      )
        throw new Error('MSI launch label missing, stale or not localized: ' + entry.name);
    }
    if (
      entry.name === required.portable &&
      (!shaPattern.test(entry.innerSha256) || entry.innerSha256 !== entry.pristineSha256)
    )
      throw new Error('portable executable is not pristine');
  }
  if (uploaded !== undefined) {
    exactSet(
      uploaded.map((entry) => entry.name),
      expected,
      'uploaded assets',
    );
    for (const entry of uploaded) {
      const file = byName.get(entry.name);
      if (entry.state !== 'uploaded' || entry.size !== file.size || entry.digest !== 'sha256:' + file.sha256) {
        throw new Error('uploaded asset mismatch: ' + entry.name);
      }
    }
  }
}
function main() {
  // All input paths are explicit. Read-only; no publish, signing, installation or download.
  const [directory, version, metadataPath, configPath, patchedPath, compilerLogPath, uploadedPath] =
    process.argv.slice(2);
  if (!compilerLogPath || process.argv.length > 9)
    throw new Error(
      'usage: node verify-release-assets.mjs DIRECTORY VERSION METADATA CONFIG PATCHED_NSI COMPILER_LOG [UPLOADED_JSON]',
    );
  const names = readdirSync(directory, { withFileTypes: true });
  if (names.some((entry) => !entry.isFile())) throw new Error('release directory contains non-files');
  const files = names.map(({ name }) => ({
    name,
    size: statSync(join(directory, name)).size,
    sha256: createHash('sha256')
      .update(readFileSync(join(directory, name)))
      .digest('hex'),
  }));
  assertLanguageSources(
    JSON.parse(readFileSync(configPath, 'utf8')),
    readFileSync(patchedPath, 'utf8'),
    readFileSync(compilerLogPath, 'utf8'),
  );
  assertStage(
    version,
    files,
    readFileSync(join(directory, checksumName), 'utf8'),
    JSON.parse(readFileSync(metadataPath, 'utf8')),
    uploadedPath ? JSON.parse(readFileSync(uploadedPath, 'utf8')) : undefined,
  );
  console.log(
    'verified ' + files.length + ' release asset files' + (uploadedPath ? ' and exact uploaded digests' : ''),
  );
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
