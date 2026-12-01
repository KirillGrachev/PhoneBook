import { useTranslation } from 'react-i18next';

import { Mail, Phone } from '@/components/icons';
import type { ContactField } from '@/lib/contactOverrides';
import { DetailRow } from '@/components/DetailRow';
import type { Contact } from '@/types';

interface ContactInfoCardProps {
  contact: Contact;
  effectiveEmail?: string;
  localFields: Set<ContactField>;
  onWrite: () => void;
  onPrompt: (field: ContactField) => void;
}

/** Mobile/email card of the contact details pane. */
export function ContactInfoCard({ contact, effectiveEmail, localFields, onWrite, onPrompt }: ContactInfoCardProps) {
  const { t } = useTranslation();
  const localMobile = localFields.has('mobilePhone');
  const localEmail = localFields.has('email');

  return (
    <div className="w-full min-w-0">
      <h3 className="text-[12px] font-bold text-muted-foreground mb-3 px-2 uppercase">{t('contactInfo')}</h3>
      <div className="bg-surface rounded-[16px] shadow-sm ring-1 ring-border/50 overflow-hidden transition-colors">
        <DetailRow
          icon={Phone}
          label={t('mobilePhone')}
          value={contact.mobilePhone}
          isLocal={localMobile}
          onClick={!contact.mobilePhone || localMobile ? () => onPrompt('mobilePhone') : undefined}
          copyable
        />
        <div className="h-px bg-border" />
        <DetailRow
          icon={Mail}
          label={t('email')}
          value={effectiveEmail}
          isLocal={localEmail}
          isLink
          onClick={localEmail ? () => onPrompt('email') : onWrite}
          showArrow={Boolean(effectiveEmail) && !localEmail}
          copyable
        />
      </div>
    </div>
  );
}
