/** App and installer language roster; native names stay in their own language. */
export const LANGUAGES = [
  { code: 'az', nativeName: 'Azərbaycanca' },
  { code: 'be', nativeName: 'Беларуская' },
  { code: 'bg', nativeName: 'Български' },
  { code: 'cs', nativeName: 'Čeština' },
  { code: 'da', nativeName: 'Dansk' },
  { code: 'de', nativeName: 'Deutsch' },
  { code: 'el', nativeName: 'Ελληνικά' },
  { code: 'en', nativeName: 'English' },
  { code: 'es', nativeName: 'Español' },
  { code: 'et', nativeName: 'Eesti' },
  { code: 'fi', nativeName: 'Suomi' },
  { code: 'fr', nativeName: 'Français' },
  { code: 'ga', nativeName: 'Gaeilge' },
  { code: 'hr', nativeName: 'Hrvatski' },
  { code: 'hu', nativeName: 'Magyar' },
  { code: 'hy', nativeName: 'Հայերեն' },
  { code: 'it', nativeName: 'Italiano' },
  { code: 'ka', nativeName: 'ქართული' },
  { code: 'kk', nativeName: 'Қазақша' },
  { code: 'ky', nativeName: 'Кыргызча' },
  { code: 'lt', nativeName: 'Lietuvių' },
  { code: 'lv', nativeName: 'Latviešu' },
  { code: 'mt', nativeName: 'Malti' },
  { code: 'nl', nativeName: 'Nederlands' },
  { code: 'pl', nativeName: 'Polski' },
  { code: 'pt', nativeName: 'Português' },
  { code: 'ro', nativeName: 'Română' },
  { code: 'ru', nativeName: 'Русский' },
  { code: 'sk', nativeName: 'Slovenčina' },
  { code: 'sl', nativeName: 'Slovenščina' },
  { code: 'sv', nativeName: 'Svenska' },
  { code: 'tg', nativeName: 'Тоҷикӣ' },
  { code: 'tk', nativeName: 'Türkmençe' },
  { code: 'uk', nativeName: 'Українська' },
  { code: 'uz', nativeName: 'Oʻzbekcha' },
] as const;

export type LanguageCode = (typeof LANGUAGES)[number]['code'];

const supportedLanguages = new Set<string>(LANGUAGES.map(({ code }) => code));

export function isLanguageCode(value: unknown): value is LanguageCode {
  return typeof value === 'string' && supportedLanguages.has(value);
}

/** Accept canonical codes or installer/OS locale tags; unknown values fall back to English. */
export function normalizeLanguage(value: unknown): LanguageCode {
  if (typeof value !== 'string') return 'en';
  const tag = value.trim().toLowerCase();
  if (!/^[a-z]{2}(?:[-_][a-z]{4})?(?:[-_](?:[a-z]{2}|[0-9]{3}))?$/.test(tag)) return 'en';
  const code = tag.slice(0, 2);
  return isLanguageCode(code) ? code : 'en';
}
