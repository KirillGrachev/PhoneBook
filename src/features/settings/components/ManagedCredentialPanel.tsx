import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { toast } from 'sonner';

import type { LdapOrgConfigDto } from '@/api/contracts';
import { configApi } from '@/api/directory';
import { TextField } from '@/components/ui/TextField';
import { translateBackendError } from '@/lib/errors';

import { primaryButton, toInput } from './settingsAdUtils';

interface Props {
  managed: boolean;
  configs: LdapOrgConfigDto[];
  onSaved: (configs: LdapOrgConfigDto[]) => void;
}

/** Only local password re-entry is offered; managed connection fields stay locked. */
export function ManagedCredentialPanel({ managed, configs, onSaved }: Props) {
  const { t } = useTranslation();
  const missing = configs.filter(
    (config) =>
      !config.useIntegratedAuth &&
      !config.hasPassword &&
      config.organization.trim() &&
      config.ldapUrl.trim() &&
      config.baseDn.trim() &&
      config.bindDn?.trim(),
  );
  if (!managed || missing.length === 0) return null;

  return (
    <section className="mb-4 rounded-[12px] border border-border bg-surface p-4 flex flex-col gap-3">
      <h2 className="font-bold text-[15px]">{t('managed.credentialTitle')}</h2>
      <p className="text-[13px] text-muted-foreground">{t('managed.credentialDescription')}</p>
      {missing.map((config) => (
        <CredentialRow key={config.organization} config={config} onSaved={onSaved} />
      ))}
    </section>
  );
}

function CredentialRow({ config, onSaved }: { config: LdapOrgConfigDto; onSaved: Props['onSaved'] }) {
  const { t } = useTranslation();
  const id = useId();
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);

  const save = async () => {
    if (busy || !password.trim()) return;
    setBusy(true);
    try {
      const identity = toInput(config);
      await configApi.setPassword(config.organization, password, identity);
      const saved = await configApi.load();
      const confirmed =
        saved.managed &&
        saved.ldapConfigs.some(
          (entry) => entry.hasPassword && JSON.stringify(toInput(entry)) === JSON.stringify(identity),
        );
      if (!confirmed) throw new Error(t('managed.credentialVerifyFailed'));
      onSaved(saved.ldapConfigs);
      toast.success(t('settings.ad.passwordSavedToast'));
    } catch (error) {
      toast.error(translateBackendError(error, t));
    } finally {
      setPassword('');
      setBusy(false);
    }
  };

  const disabled = busy || !password.trim();
  return (
    <div className="flex flex-col gap-2">
      <div className="font-semibold text-sm">{config.organization}</div>
      <TextField
        id={id}
        label={t('settings.ad.password')}
        type="password"
        value={password}
        onChange={(event) => setPassword(event.target.value)}
        autoComplete="new-password"
        disabled={busy}
      />
      <button
        type="button"
        className={primaryButton(disabled, 'px-3 py-1.5 self-start')}
        disabled={disabled}
        onClick={() => void save()}
      >
        {t('settings.ad.savePassword')}
      </button>
    </div>
  );
}
