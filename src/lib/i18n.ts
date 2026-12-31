import i18n, { type ResourceLanguage } from 'i18next';
import { initReactI18next } from 'react-i18next';

import en from '@/locales/en.json';
import ru from '@/locales/ru.json';
import { LANGUAGES, normalizeLanguage, type LanguageCode } from '@/lib/languages';

const resources = { ru: { translation: ru }, en: { translation: en } };
const localeModules = import.meta.glob<ResourceLanguage>(
  ['../locales/*.json', '!../locales/en.json', '!../locales/ru.json'],
  { import: 'default' },
);
const pending = new Map<LanguageCode, Promise<void>>();
let languageRequest = 0;
let commitQueue = Promise.resolve();
let committedLanguage: LanguageCode = 'en';

void i18n.use(initReactI18next).init({
  resources,
  lng: 'en',
  supportedLngs: LANGUAGES.map(({ code }) => code),
  fallbackLng: false,
  interpolation: { escapeValue: false },
});

/** A language is committed only after its complete local dictionary is available. */
async function loadLanguage(code: LanguageCode): Promise<void> {
  if (i18n.hasResourceBundle(code, 'translation')) return;
  const existing = pending.get(code);
  if (existing) return existing;
  const loader = localeModules[`../locales/${code}.json`];
  if (!loader) throw new Error(`Missing bundled locale: ${code}`);
  const loading = loader()
    .then((dictionary) => {
      i18n.addResourceBundle(code, 'translation', dictionary);
    })
    .finally(() => {
      pending.delete(code);
    });
  pending.set(code, loading);
  return loading;
}

/** Ignore a slow previous selection if the user picks a newer language. */
export async function changeUiLanguage(value: unknown): Promise<boolean> {
  const code = normalizeLanguage(value);
  const request = ++languageRequest;
  await loadLanguage(code);
  let applied = false;
  const commit = commitQueue.then(async () => {
    if (request !== languageRequest) return;
    await i18n.changeLanguage(code);
    if (request !== languageRequest) {
      await i18n.changeLanguage(committedLanguage);
      return;
    }
    committedLanguage = code;
    if (typeof document !== 'undefined') {
      document.documentElement.lang = code;
      document.documentElement.dir = i18n.dir(code);
    }
    applied = true;
  });
  commitQueue = commit.catch(() => undefined);
  await commit;
  return applied;
}

export default i18n;
