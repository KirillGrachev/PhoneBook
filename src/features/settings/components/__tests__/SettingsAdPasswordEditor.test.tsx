import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';

import type { LdapOrgConfigDto } from '@/api/contracts';

import { SettingsAdPasswordEditor } from '../SettingsAdPasswordEditor';

vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

const config: LdapOrgConfigDto = {
  organization: 'Synthetic',
  ldapUrl: 'ldaps://directory.invalid',
  baseDn: 'DC=fixture',
  bindDn: 'CN=fixture',
  useStartTls: false,
  allowInvalidTls: false,
  useIntegratedAuth: false,
  hasPassword: true,
};

it('clears the stored password instead of saving a nonempty draft', async () => {
  const onSave = vi.fn();
  const onClear = vi.fn();
  render(
    <SettingsAdPasswordEditor
      config={config}
      password="fixture"
      disabled={false}
      onPasswordChange={vi.fn()}
      onSave={onSave}
      onClear={onClear}
    />,
  );
  await userEvent.click(screen.getByRole('button', { name: 'settings.ad.clearPassword' }));
  expect(onClear).toHaveBeenCalledOnce();
  expect(onSave).not.toHaveBeenCalled();
});
