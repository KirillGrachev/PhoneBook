import { useTranslation } from 'react-i18next';

import { CopyButton } from '@/components/CopyButton';
import type { ContactField } from '@/lib/contactOverrides';
import { cn } from '@/lib/utils';

interface IpPhoneSectionProps {
  ipPhone?: string;
  fullIpPhone?: string;
  localFields: Set<ContactField>;
  onPrompt?: (field: ContactField) => void;
}

/** An accent block with IP telephony numbers; empty slots can be filled locally. */
export function IpPhoneSection({ ipPhone, fullIpPhone, localFields, onPrompt }: IpPhoneSectionProps) {
  const { t } = useTranslation();
  const ipLocal = localFields.has('ipPhone');
  const fullLocal = localFields.has('fullIpPhone');

  const label = (text: string, local: boolean) => (
    <span className="text-[14px] font-bold text-white/80 uppercase flex items-center gap-2">
      {text}
      {local && (
        <span className="rounded-full bg-white/20 px-1.5 py-0.5 text-[10px] font-bold not-italic tracking-wide">
          {t('localValue')}
        </span>
      )}
    </span>
  );

  const emptyValue = (field: 'ipPhone' | 'fullIpPhone', label: string, className?: string) => (
    <div
      role={onPrompt ? 'button' : undefined}
      tabIndex={onPrompt ? 0 : undefined}
      onClick={onPrompt ? () => onPrompt(field) : undefined}
      onKeyDown={
        onPrompt
          ? (event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                onPrompt(field);
              }
            }
          : undefined
      }
      className={cn(
        'flex-1 flex flex-col gap-1.5 min-w-0 items-center justify-center px-2 sm:px-4 md:px-6 lg:px-8',
        onPrompt &&
          'cursor-pointer rounded-[14px] hover:bg-white/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-white/60',
        className,
      )}
    >
      <span className="text-[14px] font-bold text-white/80 uppercase">{label}</span>
      <span className="text-[32px] md:text-[36px] lg:text-[42px] font-black leading-tight drop-shadow-sm" aria-hidden>
        —
      </span>
    </div>
  );

  return (
    <div className="w-full min-w-0 bg-primary text-white rounded-[20px] p-5 sm:p-6 shadow-sm mb-6 sm:mb-8 overflow-hidden relative">
      <div className="flex flex-col sm:flex-row relative z-10 w-full justify-stretch items-stretch text-center">
        {ipPhone ? (
          <div className="flex-1 flex flex-col gap-1.5 min-w-0 items-center justify-center pb-6 sm:pb-0 sm:px-4 md:px-6 lg:px-8">
            {label(t('ipPhone'), ipLocal)}
            <div
              className={cn(
                'inline-flex items-center justify-center gap-2 max-w-full',
                ipLocal && onPrompt && 'cursor-pointer rounded-[10px] hover:bg-white/10',
              )}
              onClick={ipLocal && onPrompt ? () => onPrompt('ipPhone') : undefined}
            >
              <span
                className="text-[30px] sm:text-[32px] md:text-[36px] lg:text-[42px] font-black leading-tight drop-shadow-sm break-words select-text"
                title={ipPhone}
              >
                {ipPhone}
              </span>
              <CopyButton text={ipPhone} className="shrink-0" />
            </div>
          </div>
        ) : (
          emptyValue('ipPhone', t('ipPhone'), 'pb-6 sm:pb-0')
        )}

        {fullIpPhone ? (
          <div
            className={cn(
              'flex-1 flex flex-col gap-1.5 min-w-0 items-center justify-center pt-6 sm:pt-0 px-2 sm:px-4 md:px-6 lg:px-8',
              ipPhone && 'border-t sm:border-t-0 sm:border-l border-white/20',
            )}
          >
            {label(t('fullIpPhone'), fullLocal)}
            <div
              className={cn(
                'inline-flex items-center justify-center gap-2 max-w-full',
                fullLocal && onPrompt && 'cursor-pointer rounded-[10px] hover:bg-white/10',
              )}
              onClick={fullLocal && onPrompt ? () => onPrompt('fullIpPhone') : undefined}
            >
              <span
                className={cn(
                  'font-black leading-tight drop-shadow-sm break-words select-text',
                  ipPhone
                    ? 'text-[18px] sm:text-[22px] md:text-[24px] lg:text-[28px]'
                    : 'text-[28px] sm:text-[32px] md:text-[36px] lg:text-[42px]',
                )}
                title={fullIpPhone}
              >
                {fullIpPhone}
              </span>
              <CopyButton text={fullIpPhone} className="shrink-0" />
            </div>
          </div>
        ) : (
          emptyValue('fullIpPhone', t('fullIpPhone'), 'pt-6 sm:pt-0 border-t sm:border-t-0 sm:border-l border-white/20')
        )}
      </div>
    </div>
  );
}
