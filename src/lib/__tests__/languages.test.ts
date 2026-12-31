import { afterEach, describe, expect, it, vi } from 'vitest';
import i18n, { changeUiLanguage } from '@/lib/i18n';
import { LANGUAGES, normalizeLanguage } from '@/lib/languages';

afterEach(async () => {
  await changeUiLanguage('en');
});

describe('UI language contract', () => {
  it('normalizes all 35 installer locale codes and rejects unsupported values', () => {
    expect(LANGUAGES).toHaveLength(35);
    expect(new Set(LANGUAGES.map(({ code }) => code)).size).toBe(35);
    for (const { code } of LANGUAGES) {
      expect(normalizeLanguage(code)).toBe(code);
      expect(normalizeLanguage(` ${code.toUpperCase()}-XX `)).toBe(code);
    }
    expect(normalizeLanguage('az-Latn-AZ')).toBe('az');
    expect(normalizeLanguage('uz_Latn_UZ')).toBe('uz');
    expect(normalizeLanguage('es-419')).toBe('es');
    for (const invalid of ['zz', 'de-DE-x', 'de123', '', null, 42]) expect(normalizeLanguage(invalid)).toBe('en');
  });
  it('loads all 35 real dictionaries, sets document language and never falls back to another locale', async () => {
    for (const { code } of LANGUAGES) {
      await expect(changeUiLanguage(code)).resolves.toBe(true);
      expect(i18n.resolvedLanguage).toBe(code);
      expect(document.documentElement.lang).toBe(code);
      expect(document.documentElement.dir).toBe('ltr');
      expect(i18n.t('settings')).not.toBe('settings');
      expect(i18n.t('settings.externalIntervalHours', { count: 21 })).toContain('21');
      expect(i18n.t('settings.nonexistent')).toBe('settings.nonexistent');
    }
  });
  it('does not commit a delayed stale language or document metadata', async () => {
    await changeUiLanguage('fr');
    const apply = i18n.changeLanguage.bind(i18n);
    let complete!: () => void;
    let entered!: () => void;
    const started = new Promise<void>((resolve) => {
      entered = resolve;
    });
    const gate = new Promise<void>((resolve) => {
      complete = resolve;
    });
    const spy = vi.spyOn(i18n, 'changeLanguage').mockImplementationOnce(async (code) => {
      entered();
      await gate;
      return apply(code);
    });
    const stale = changeUiLanguage('ru');
    await started;
    const latest = changeUiLanguage('de');
    complete();
    try {
      await expect(stale).resolves.toBe(false);
      await expect(latest).resolves.toBe(true);
      expect(i18n.resolvedLanguage).toBe('de');
      expect(document.documentElement.lang).toBe('de');
    } finally {
      spy.mockRestore();
    }
  });
  it('commits only the last rapid selection', async () => {
    await Promise.all([changeUiLanguage('fr'), changeUiLanguage('de'), changeUiLanguage('ga')]);
    expect(i18n.resolvedLanguage).toBe('ga');
    expect(document.documentElement.lang).toBe('ga');
  });
});
