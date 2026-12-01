import { useTranslation } from 'react-i18next';

import { Briefcase, Building2, MapPin, Network, UserRound } from '@/components/icons';
import { DetailRow } from '@/components/DetailRow';
import type { ContactField } from '@/lib/contactOverrides';
import { personNameForLanguage } from '@/lib/transliteration';
import type { Contact } from '@/types';

interface CompanyInfoCardProps {
  contact: Contact;
  localFields: Set<ContactField>;
  onDepartmentClick?: (department: string, organization?: string) => void;
  onTitleClick?: (title: string, organization?: string) => void;
  onOfficeClick?: (office: string, organization?: string) => void;
  onManagerClick?: (manager: string, managerId?: string) => void;
  onPrompt: (field: ContactField) => void;
}

/** Organization/department/title/office/manager card. */
export function CompanyInfoCard({
  contact,
  localFields,
  onDepartmentClick,
  onTitleClick,
  onOfficeClick,
  onManagerClick,
  onPrompt,
}: CompanyInfoCardProps) {
  const { t, i18n } = useTranslation();
  const isLocal = (field: ContactField) => localFields.has(field);

  return (
    <div className="w-full min-w-0">
      <h3 className="text-[12px] font-bold text-muted-foreground mb-3 px-2 uppercase">{t('positionInCompany')}</h3>
      <div className="bg-surface rounded-[16px] shadow-sm ring-1 ring-border/50 overflow-hidden transition-colors">
        <DetailRow
          icon={Building2}
          label={t('organization')}
          value={contact.organization}
          isLocal={isLocal('organization')}
          onClick={!contact.organization || isLocal('organization') ? () => onPrompt('organization') : undefined}
          copyable
        />
        <div className="h-px bg-border" />
        <DetailRow
          icon={Network}
          label={t('department')}
          value={contact.department}
          isLocal={isLocal('department')}
          onClick={
            !contact.department || isLocal('department')
              ? () => onPrompt('department')
              : onDepartmentClick
                ? () => onDepartmentClick(contact.department as string, contact.organization)
                : undefined
          }
          showArrow={Boolean(contact.department) && !isLocal('department') && Boolean(onDepartmentClick)}
          copyable
        />
        <div className="h-px bg-border" />
        <DetailRow
          icon={Briefcase}
          label={t('jobTitle')}
          value={contact.jobTitle}
          isLocal={isLocal('jobTitle')}
          onClick={
            !contact.jobTitle || isLocal('jobTitle')
              ? () => onPrompt('jobTitle')
              : onTitleClick
                ? () => onTitleClick(contact.jobTitle as string, contact.organization)
                : undefined
          }
          showArrow={Boolean(contact.jobTitle) && !isLocal('jobTitle') && Boolean(onTitleClick)}
          copyable
        />
        <div className="h-px bg-border" />
        <DetailRow
          icon={MapPin}
          label={t('office')}
          value={contact.office}
          isLocal={isLocal('office')}
          onClick={
            !contact.office || isLocal('office')
              ? () => onPrompt('office')
              : onOfficeClick
                ? () => onOfficeClick(contact.office as string, contact.organization)
                : undefined
          }
          showArrow={Boolean(contact.office) && !isLocal('office') && Boolean(onOfficeClick)}
          copyable
        />
        <div className="h-px bg-border" />
        <DetailRow
          icon={UserRound}
          label={t('manager')}
          value={contact.manager ? personNameForLanguage(contact.manager, i18n.language) : undefined}
          isLocal={isLocal('manager')}
          onClick={
            !contact.manager || isLocal('manager')
              ? () => onPrompt('manager')
              : onManagerClick
                ? () => onManagerClick(contact.manager as string, contact.managerId)
                : undefined
          }
          showArrow={Boolean(contact.manager) && !isLocal('manager') && Boolean(onManagerClick)}
          copyable
        />
      </div>
    </div>
  );
}
