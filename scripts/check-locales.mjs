import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const readText = (path) => readFileSync(resolve(root, path), 'utf8');
const locales = [...readText('src/lib/languages.ts').matchAll(/code: '([a-z]{2})'/g)].map((match) => match[1]);
const installer = readdirSync(resolve(root, 'src-tauri/installer/wixui'))
  .filter((name) => /^[a-z]{2}-[A-Z]{2}\.wxl$/.test(name))
  .map((name) => name.slice(0, 2));
const native = readText('src-tauri/src/services/config/model.rs').match(
  /match code \{([\s\S]*?)=>\s*(?:\{\s*)?code\.to_string\(\)/,
);
const nativeLocales = [...(native?.[1] ?? '').matchAll(/"([a-z]{2})"/g)].map((match) => match[1]);
const files = readdirSync(resolve(root, 'src/locales')).filter((name) => name.endsWith('.json'));
const fileLocales = files.map((name) => name.slice(0, -5));
const same = (left, right) => JSON.stringify([...left].sort()) === JSON.stringify([...right].sort());
const errors = [];
if (
  locales.length !== 35 ||
  new Set(locales).size !== 35 ||
  !same(locales, installer) ||
  !same(locales, nativeLocales)
) {
  errors.push('Frontend, native configuration and 35 MSI locale rosters must match exactly.');
}
if (!same(locales, fileLocales)) {
  errors.push(
    `Dictionary roster mismatch: missing ${locales.filter((code) => !fileLocales.includes(code)).join(', ')}; unexpected ${fileLocales.filter((code) => !locales.includes(code)).join(', ')}`,
  );
}
const PLURAL = /_(zero|one|two|few|many|other)$/;
const baseKey = (key) => key.replace(PLURAL, '');
const placeholders = (value) => [...value.matchAll(/\{\{\s*([\w.]+)\s*\}\}/g)].map((match) => match[1]);

function leaves(value, prefix = '', result = new Map()) {
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    for (const [key, child] of Object.entries(value)) leaves(child, prefix ? `${prefix}.${key}` : key, result);
  } else {
    if (result.has(prefix)) throw new Error(`Duplicate logical key: ${prefix}`);
    if (typeof value !== 'string' || !value.trim() || /\uFFFD/.test(value)) throw new Error(`Invalid text: ${prefix}`);
    result.set(prefix, value);
  }
  return result;
}

const reference = leaves(JSON.parse(readText('src/locales/en.json')));
const logicalKeys = new Set([...reference.keys()].map(baseKey));
const pluralKeys = new Set([...reference.keys()].filter((key) => PLURAL.test(key)).map(baseKey));
// Native names, protocol/brand labels, symbols, and borrowed words can correctly be identical.
// A whole copied dictionary (or systematic English fallback) must never pass as a translation.
const identicalAllowed = new Set([
  'langRu',
  'langEn',
  'trueconf',
  'kmarudaTab',
  'settings.ad.useStartTls',
  'emailPrompt.placeholder',
  'contactFieldPrompt.phonePlaceholder',
]);
// Reviewed identical loanwords, labels and technical terms by locale.
const identicalByLocale = {
  cs: ['holding', 'settings.ad.testServer'],
  da: ['themeSystem', 'version', 'settings.ad.testServer'],
  de: ['themeSystem', 'version', 'settings.ad.testServer'],
  es: ['localValue'],
  et: ['settings.ad.testServer'],
  fr: ['animations', 'action.confirmTitle', 'localValue'],
  it: ['settings.ad.testServer'],
  nl: ['holding', 'sync.records', 'settings.ad.testServer'],
  pl: ['holding'],
  pt: ['localValue'],
  ru: ['settings.ad.baseDn'],
  sk: ['holding', 'settings.ad.testServer'],
  sv: ['themeSystem', 'version', 'settings.ad.testServer'],
};
for (const code of fileLocales) {
  const dict = leaves(JSON.parse(readText(`src/locales/${code}.json`)));
  const categories = new Intl.PluralRules(code).resolvedOptions().pluralCategories;
  const expected = [...logicalKeys].flatMap((key) =>
    pluralKeys.has(key) ? categories.map((category) => `${key}_${category}`) : [key],
  );
  for (const key of expected.filter((key) => !dict.has(key))) errors.push(`${code}: missing ${key}`);
  for (const key of [...dict.keys()].filter((key) => !expected.includes(key)))
    errors.push(`${code}: unexpected ${key}`);
  for (const [key, value] of dict) {
    const source = reference.get(key) ?? reference.get(`${baseKey(key)}_other`);
    if (source === undefined) continue;
    if (!same(placeholders(source), placeholders(value))) errors.push(`${code}: placeholder mismatch in ${key}`);
    if (value === key || value === baseKey(key)) errors.push(`${code}: raw key in ${key}`);
    if (code !== 'en' && value === source && !identicalAllowed.has(key) && !identicalByLocale[code]?.includes(key)) {
      errors.push(`${code}: untranslated English text in ${key}`);
    }
  }
}
if (errors.length > 0) {
  errors.forEach((error) => console.error(error));
  process.exit(1);
}
console.log(
  `Locale coverage checked: ${locales.length} dictionaries, ${logicalKeys.size} logical keys, exact CLDR categories and placeholders.`,
);
