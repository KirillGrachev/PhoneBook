import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import {
  assertStage,
  assertLanguageSources,
  namesForVersion,
  msiLanguages,
  nsisLanguages,
} from './verify-release-assets.mjs';
const version = '0.2.39',
  n = namesForVersion(version);
const fakeHash = (i) => i.toString(16).padStart(64, '0');
function fixture() {
  const names = [...Object.keys(n.msi), n.setup, n.portable, n.sbom, n.checksums, n.symbols];
  const files = names.map((name, i) => ({ name, size: i + 1, sha256: fakeHash(i + 1) }));
  files.find((f) => f.name === n.unified).sha256 = files.find((f) => f.name === n.en).sha256;
  const checksums = files
    .filter((f) => f.name !== n.checksums)
    .map((f) => f.sha256 + '  ' + f.name)
    .join('\n');
  const metadata = files
    .filter((f) => f.name in n.msi || f.name === n.setup || f.name === n.portable)
    .map((f) => ({
      name: f.name,
      sha256: f.sha256,
      version,
      signature: 'NotSigned',
      language: n.msi[f.name],
      ...(f.name in n.msi
        ? {
            productName: 'KMAruda PhoneBook',
            upgradeCode: '{3886CC2B-C1D3-5C71-99F2-F896DBA7EEB2}',
            crossLanguageUpgrade: true,
            launchText: n.msi[f.name] === 1033 ? 'Launch KMAruda PhoneBook' : 'localized ' + n.msi[f.name],
            expectedLaunchText: n.msi[f.name] === 1033 ? 'Launch KMAruda PhoneBook' : 'localized ' + n.msi[f.name],
          }
        : {}),
      ...(f.name === n.portable ? { innerSha256: fakeHash(99), pristineSha256: fakeHash(99) } : {}),
    }));
  const uploaded = files.map((f) => ({ name: f.name, size: f.size, digest: 'sha256:' + f.sha256, state: 'uploaded' }));
  return { files, checksums, metadata, uploaded };
}
function run(f) {
  assertStage(version, f.files, f.checksums, f.metadata, f.uploaded);
}
test('exact 35 locales, unified, NSIS, pristine portable, SBOM, required symbols and remote assets pass', () => {
  assert.equal(Object.keys(msiLanguages).length, 35);
  assert.equal(nsisLanguages.length, 35);
  run(fixture());
  const f = fixture();
  f.files = f.files.filter((x) => x.name !== n.symbols);
  f.uploaded = f.uploaded.filter((x) => x.name !== n.symbols);
  f.checksums = f.checksums
    .split('\n')
    .filter((x) => !x.endsWith(n.symbols))
    .join('\n');
  assert.throws(() => run(f), /release assets/);
});
test('exact stage detects renamed/duplicate/missing files and checksums', () => {
  for (const mutate of [
    (f) => {
      f.files[0].name = 'incorrect.msi';
    },
    (f) => {
      f.files[0].name = f.files[1].name;
    },
    (f) => {
      f.files.pop();
    },
    (f) => {
      f.checksums += '\n' + f.checksums.split('\n')[0];
    },
    (f) => {
      f.checksums = f.checksums.replace(fakeHash(1), fakeHash(900));
    },
  ]) {
    const f = fixture();
    mutate(f);
    assert.throws(() => run(f));
  }
});
test('unified MSI, LCID, version, signature and pristine portable fail closed', () => {
  const f = fixture();
  const unified = f.files.find((x) => x.name === n.unified);
  f.checksums = f.checksums.replace(unified.sha256 + '  ' + unified.name, fakeHash(900) + '  ' + unified.name);
  unified.sha256 = fakeHash(900);
  assert.throws(() => run(f), /unified/);
  for (const mutate of [
    (g) => {
      g.metadata[0].version = '0.2.38';
    },
    (g) => {
      g.metadata[0].language = 1033;
    },
    (g) => {
      g.metadata[0].signature = 'HashMismatch';
    },
    (g) => {
      g.metadata[0].sha256 = fakeHash(777);
    },
    (g) => {
      g.metadata[0].productName = 'Other app';
    },
    (g) => {
      g.metadata[0].upgradeCode = '{other}';
    },
    (g) => {
      g.metadata[0].crossLanguageUpgrade = false;
    },
    (g) => {
      g.metadata[0].launchText = 'wrong label';
    },
    (g) => {
      g.metadata[0].launchText = g.metadata[0].expectedLaunchText = 'Launch KMAruda PhoneBook';
    },
    (g) => {
      g.metadata.find((x) => x.name === n.portable).innerSha256 = fakeHash(100);
    },
  ]) {
    const g = fixture();
    mutate(g);
    assert.throws(() => run(g));
  }
});
test('exact server metadata missing digest, renamed, wrong byte size, state, duplicate or wrong digest', () => {
  for (const mutate of [
    (f) => {
      delete f.uploaded[0].digest;
    },
    (f) => {
      f.uploaded[0].size++;
    },
    (f) => {
      f.uploaded[0].state = 'new';
    },
    (f) => {
      f.uploaded[0].name = 'other';
    },
    (f) => {
      f.uploaded[0].name = f.uploaded[1].name;
    },
    (f) => {
      f.uploaded[0].digest = 'sha256:' + fakeHash(999);
    },
  ]) {
    const f = fixture();
    mutate(f);
    assert.throws(() => run(f));
  }
});
test('stock language config and patched 35 NSIS directives are exact; fallback warnings fail', () => {
  const config = {
    bundle: {
      windows: {
        wix: {
          language: Object.fromEntries(
            Object.keys(msiLanguages)
              .slice(0, 24)
              .map((lang) => [lang, { localePath: 'installer/wixui/' + lang + '.wxl' }]),
          ),
          upgradeCode: '3886cc2b-c1d3-5c71-99f2-f896dba7eeb2',
        },
        nsis: { languages: nsisLanguages.slice(0, 29), displayLanguageSelector: true },
      },
    },
  };
  const source = nsisLanguages
    .map((x) => '!insertmacro MUI_LANGUAGE "' + x + '"\n!include "C:\\temp\\' + x + '.nsh"')
    .join('\n');
  assertLanguageSources(config, source, '');
  assert.throws(() => assertLanguageSources(config, source.replace('Turkmen', 'English'), ''));
  assert.throws(() => assertLanguageSources(config, source, 'warning 6040'));
  assert.throws(() => assertLanguageSources(config, source, 'is missing, using fallback'));
  assert.throws(() => assertLanguageSources(config, source, 'warning 6030: LangString set multiple times for 1059'));
  assert.throws(() => assertLanguageSources(config, source + '\n!include "English.nsh"', ''));
  assert.throws(() => assertLanguageSources(config, source.replace('Turkmen.nsh', 'French.nsh'), ''));
  const wrongSource = structuredClone(config);
  wrongSource.bundle.windows.wix.language['ru-RU'].localePath = 'other-file.wxl';
  assert.throws(() => assertLanguageSources(wrongSource, source, ''), /WXL/);
  const wrongUpgrade = structuredClone(config);
  wrongUpgrade.bundle.windows.wix.upgradeCode = 'wrong';
  assert.throws(() => assertLanguageSources(wrongUpgrade, source, ''), /UpgradeCode/);
  const disabledSelector = structuredClone(config);
  disabledSelector.bundle.windows.nsis.displayLanguageSelector = false;
  assert.throws(() => assertLanguageSources(disabledSelector, source, ''), /selector/);
});

test('checked-in release overlay, 35 WXL sources and custom language assets are consistent', () => {
  const read = (path) => readFileSync(new URL('../' + path, import.meta.url), 'utf8');
  const config = JSON.parse(read('src-tauri/tauri.release-locales.json'));
  const regular = JSON.parse(read('src-tauri/tauri.conf.json'));
  assert.deepEqual(regular.bundle.windows.wix.language, { 'ru-RU': { localePath: 'installer/wixui/ru-RU.wxl' } });
  assert.deepEqual(regular.bundle.windows.nsis.languages, ['Russian', 'English']);
  const source = nsisLanguages
    .map((lang) => '!insertmacro MUI_LANGUAGE "' + lang + '"\n!include "' + lang + '.nsh"')
    .join('\n');
  assertLanguageSources(config, source, '');
  const originals = readdirSync(new URL('../src-tauri/installer/wixui', import.meta.url));
  assert.deepEqual(
    originals.sort(),
    Object.keys(msiLanguages)
      .map((lang) => lang + '.wxl')
      .sort(),
  );
  const keys = [
    'TauriLanguage',
    'TauriCodepage',
    'LaunchApp',
    'DowngradeErrorMessage',
    'PathEnvVarFeature',
    'InstallAppFeature',
  ];
  for (const [locale, lcid] of Object.entries(msiLanguages)) {
    const wxl = read('src-tauri/installer/wixui/' + locale + '.wxl');
    assert.ok(wxl.includes('Culture="' + locale + '"'), locale);
    assert.ok(!wxl.includes('KMAruda LAPS'), locale);
    for (const key of keys) {
      assert.equal([...wxl.matchAll(new RegExp('<String Id="' + key + '">', 'g'))].length, 1, locale + '/' + key);
    }
    assert.ok(wxl.includes('<String Id="TauriLanguage">' + lcid + '</String>'), locale);
    const launch = /<String Id="LaunchApp">([^<]+)<\/String>/.exec(wxl)[1];
    assert.ok(launch.includes('KMAruda PhoneBook'), locale);
    if (locale !== 'en-US') assert.notEqual(launch, 'Launch KMAruda PhoneBook', locale);
  }
  const customNsis = {
    Azerbaijani: 1068,
    Kazakh: 1087,
    Kyrgyz: 1088,
    Maltese: 1082,
    Tajik: 1064,
    Turkmen: 1090,
  };
  for (const [name, lcid] of Object.entries(customNsis)) {
    const nlf = read('src-tauri/installer/nsis/nlf/' + name + '.nlf');
    assert.ok(
      nlf.split(/\r?\n/).some((line) => line === String(lcid)),
      name,
    );
    const mui = read('src-tauri/installer/nsis/mui/' + name + '.nsh');
    assert.ok(mui.includes('LANGFILE "' + name + '"'), name);
    const strings = read('src-tauri/installer/nsis/tauri/' + name + '.nsh');
    assert.ok(strings.includes('LangString chooseHowToInstall '), name);
  }
  for (const [name, path] of Object.entries(config.bundle.windows.nsis.customLanguageFiles)) {
    assert.equal(path, 'installer/nsis/native/' + name + '.nsh');
    const text = read('src-tauri/' + path);
    assert.ok(text.includes('LangString chooseHowToInstall '), name);
  }
  assert.ok(
    read('src-tauri/installer/main.wxs').includes('Id="WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT" Value="!(loc.LaunchApp)"'),
  );
  assert.ok(!read('src-tauri/installer/hooks.nsh').includes('MUI_FINISHPAGE_RUN_TEXT'));
});
