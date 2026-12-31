import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';

import i18n, { changeUiLanguage } from '@/lib/i18n';
import { SyncMetaLine } from '../SyncMetaLine';

const syncState = { organization: 'test-org', lastSyncAt: null, lastCount: null };

afterEach(async () => {
  await changeUiLanguage('en');
});

describe('SyncMetaLine', () => {
  it('wraps a localized synchronization error inside the card instead of truncating it', async () => {
    await changeUiLanguage('de');
    const expected = i18n.t('errors.LDAP_TIMEOUT');
    render(
      <SyncMetaLine organization="test-org" locale="de" syncStates={[{ ...syncState, lastError: 'LDAP_TIMEOUT' }]} />,
    );
    const text = screen.getByText(expected);
    expect(text).toHaveClass('break-words');
    expect(text.className).not.toContain('truncate');
    expect(screen.getByTitle(expected)).toBeInTheDocument();
  });
  it('shows a stable code in the active locale and never shows a legacy raw message', async () => {
    await changeUiLanguage('fr');
    const { rerender } = render(
      <SyncMetaLine organization="test-org" locale="fr" syncStates={[{ ...syncState, lastError: 'LDAP_AUTH' }]} />,
    );
    expect(screen.getByText(i18n.t('errors.LDAP_AUTH'))).toBeTruthy();
    rerender(
      <SyncMetaLine
        organization="test-org"
        locale="fr"
        syncStates={[{ ...syncState, lastError: 'private-test-error' }]}
      />,
    );
    expect(screen.getByText(i18n.t('sync.errorShort'))).toBeTruthy();
    expect(screen.queryByText('private-test-error')).toBeNull();
    expect(screen.queryByTitle('private-test-error')).toBeNull();
  });
});
