import { afterEach, describe, expect, it } from 'vitest';

import i18n, { changeUiLanguage } from '@/lib/i18n';
import { translateBackendError } from '@/lib/errors';
import { LANGUAGES } from '@/lib/languages';

afterEach(async () => {
  await changeUiLanguage('en');
});

describe('translated backend errors', () => {
  it('does not render untrusted details in any UI language', async () => {
    const payload = { code: 'LDAP_AUTH', message: 'raw error', details: 'private-test-data' };
    for (const { code } of LANGUAGES) {
      await changeUiLanguage(code);
      const translated = translateBackendError(payload, i18n.t.bind(i18n));
      expect(translated, code).toBe(i18n.t('errors.LDAP_AUTH'));
      expect(translated, code).not.toContain('private-test-data');
      expect(translated, code).not.toContain('raw error');
      expect(translated, code).not.toBe('errors.LDAP_AUTH');
    }
  });
  it('uses the localized unknown message for an unknown error code', async () => {
    await changeUiLanguage('ru');
    expect(translateBackendError({ code: 'UNRECOGNIZED', message: 'raw secret' }, i18n.t.bind(i18n))).toBe(
      i18n.t('errors.UNKNOWN'),
    );
  });
});
