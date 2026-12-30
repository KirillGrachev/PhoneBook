import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { LdapOrgConfigDto } from '@/api/contracts';
import { ManagedCredentialPanel } from '../ManagedCredentialPanel';
import { toInput } from '../settingsAdUtils';

const mocks = vi.hoisted(() => ({ setPassword: vi.fn(), load: vi.fn(), success: vi.fn(), error: vi.fn() }));
vi.mock('@/api/directory', () => ({ configApi: { setPassword: mocks.setPassword, load: mocks.load } }));
vi.mock('sonner', () => ({ toast: { success: mocks.success, error: mocks.error } }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

const fixture: LdapOrgConfigDto = {
  organization: 'Synthetic managed connection',
  ldapUrl: 'ldaps://fixture.invalid',
  baseDn: 'DC=fixture',
  bindDn: 'CN=fixture',
  useStartTls: false,
  allowInvalidTls: false,
  useIntegratedAuth: false,
  hasPassword: false,
};

describe('Managed credential re-entry', () => {
  beforeEach(() => vi.resetAllMocks());

  it('does not expose inputs for unmanaged, integrated, incomplete or already provisioned connections', () => {
    const { rerender } = render(<ManagedCredentialPanel managed={false} configs={[fixture]} onSaved={vi.fn()} />);
    expect(screen.queryByLabelText('settings.ad.password')).toBeNull();
    rerender(
      <ManagedCredentialPanel
        managed
        configs={[
          { ...fixture, useIntegratedAuth: true },
          { ...fixture, organization: 'Incomplete', bindDn: null },
          { ...fixture, organization: 'Provisioned', hasPassword: true },
        ]}
        onSaved={vi.fn()}
      />,
    );
    expect(screen.queryByLabelText('settings.ad.password')).toBeNull();
    expect(mocks.setPassword).not.toHaveBeenCalled();
  });

  it('accepts only a new password for the exact configured identity', async () => {
    const saved = { ...fixture, hasPassword: true };
    mocks.setPassword.mockResolvedValue(undefined);
    mocks.load.mockResolvedValue({ managed: true, ldapConfigs: [saved] });
    const onSaved = vi.fn();
    render(<ManagedCredentialPanel managed configs={[fixture]} onSaved={onSaved} />);
    const input = screen.getByLabelText('settings.ad.password');
    const button = screen.getByRole('button', { name: 'settings.ad.savePassword' });
    expect(input).toHaveAttribute('type', 'password');
    expect(input).toHaveValue('');
    expect(button).toBeDisabled();
    expect(screen.queryByText(fixture.ldapUrl)).toBeNull();
    expect(screen.queryByText(fixture.baseDn)).toBeNull();
    expect(screen.queryByText(fixture.bindDn!)).toBeNull();
    await userEvent.type(input, 'fixture-secret');
    await userEvent.click(button);
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith([saved]));
    expect(mocks.setPassword).toHaveBeenCalledOnce();
    expect(mocks.setPassword).toHaveBeenCalledWith(fixture.organization, 'fixture-secret', toInput(fixture));
    expect(mocks.success).toHaveBeenCalledOnce();
    expect(input).toHaveValue('');
  });

  it('fails closed if the managed identity changes or saving is rejected', async () => {
    mocks.setPassword.mockRejectedValue(new Error('rejected synthetic request'));
    const onSaved = vi.fn();
    render(<ManagedCredentialPanel managed configs={[fixture]} onSaved={onSaved} />);
    const input = screen.getByLabelText('settings.ad.password');
    await userEvent.type(input, 'fixture-secret');
    await userEvent.click(screen.getByRole('button', { name: 'settings.ad.savePassword' }));
    await waitFor(() => expect(mocks.error).toHaveBeenCalledOnce());
    expect(mocks.load).not.toHaveBeenCalled();
    expect(onSaved).not.toHaveBeenCalled();
    expect(mocks.success).not.toHaveBeenCalled();
    expect(input).toHaveValue('');
  });
});
