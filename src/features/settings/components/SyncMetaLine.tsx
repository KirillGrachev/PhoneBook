import { ShieldAlert } from '@/components/icons';
import { useTranslation } from 'react-i18next';

import { formatRelativeTime } from '@/lib/utils';

export interface SyncMetaLineProps {
  organization: string;
  syncStates: {
    organization: string;
    lastSyncAt: number | null;
    lastCount: number | null;
    lastError: string | null;
    verificationRequired?: boolean;
  }[];
  locale: string;
}

/** The last-sync status row of an organization. */
export function SyncMetaLine({ organization, syncStates, locale }: SyncMetaLineProps) {
  const { t } = useTranslation();
  const meta = syncStates.find((state) => state.organization === organization);
  if (!organization || !meta) {
    return null;
  }

  if (meta.verificationRequired) {
    return <span className="text-[13px] text-amber-500 font-medium">{t('sync.verificationRequired')}</span>;
  }

  if (meta.lastError) {
    const code = meta.lastError;
    const text = /^[A-Z][A-Z_]*$/.test(code) ? t([`errors.${code}`, 'sync.errorShort']) : t('sync.errorShort');
    return (
      <span
        className="flex items-start gap-1.5 text-[13px] text-red-500 font-medium min-w-0 w-full text-left"
        title={text}
      >
        <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" aria-hidden />
        <span className="min-w-0 flex-1 whitespace-normal break-words [overflow-wrap:anywhere]">{text}</span>
      </span>
    );
  }
  if (meta.lastSyncAt) {
    return (
      <span className="flex items-center gap-1.5 text-[13px] text-muted-foreground font-medium">
        {t('sync.lastSync', { time: formatRelativeTime(meta.lastSyncAt, locale) })}
        {meta.lastCount !== null && ` · ${t('sync.records', { count: meta.lastCount })}`}
      </span>
    );
  }
  return <span className="text-[13px] text-muted-foreground font-medium">{t('sync.never')}</span>;
}
