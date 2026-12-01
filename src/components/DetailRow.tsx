import type { IconComponent } from '@/components/icons';
import { ArrowRight } from '@/components/icons';
import { useTranslation } from 'react-i18next';

import { CopyButton } from '@/components/CopyButton';
import { devLog } from '@/lib/devlog';
import { cn } from '@/lib/utils';

interface DetailRowProps {
  icon: IconComponent;
  label: string;
  value?: string;
  isLink?: boolean;
  onClick?: () => void;
  showArrow?: boolean;
  copyable?: boolean;
  /** The value was filled locally instead of coming from AD. */
  isLocal?: boolean;
}

/** A contact card row: icon, label, value, copy, arrow. */
export function DetailRow({
  icon: Icon,
  label,
  value,
  isLink = false,
  onClick,
  showArrow = false,
  copyable = false,
  isLocal = false,
}: DetailRowProps) {
  const { t } = useTranslation();
  const handleClick = onClick
    ? () => {
        devLog('navigate', { label, value: value ?? null });
        onClick();
      }
    : undefined;

  return (
    <div
      className={cn(
        'flex items-center gap-4 px-5 py-3 transition-colors group',
        onClick ? 'cursor-pointer hover:bg-surface-hover active:bg-surface-active' : 'hover:bg-surface-hover',
      )}
      onClick={handleClick}
      onKeyDown={
        handleClick
          ? (event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                handleClick();
              }
            }
          : undefined
      }
      role={onClick ? 'button' : undefined}
      tabIndex={onClick ? 0 : undefined}
    >
      <div className="w-[36px] h-[36px] flex items-center justify-center shrink-0 text-primary">
        <Icon className="w-[36px] h-[36px]" aria-hidden />
      </div>
      <div className="flex-1 overflow-hidden">
        <div className="text-[12px] font-semibold text-muted-foreground mb-0.5 transition-colors flex items-center gap-2">
          {label}
          {isLocal && (
            <span className="rounded-full bg-primary/10 px-1.5 py-0.5 text-[10px] font-bold uppercase tracking-wide text-primary">
              {t('localValue')}
            </span>
          )}
        </div>
        <div
          title={value}
          className={cn(
            // Without truncate: in narrow windows long emails and job titles
            // carried to the next line, rather than hidden under "...".
            'text-[15px] break-words border-b border-transparent min-h-[21px] transition-colors select-text',
            !value ? 'text-muted-foreground italic' : isLink ? 'text-primary' : 'text-foreground font-medium',
          )}
        >
          {value || t('empty')}
        </div>
      </div>
      {copyable && value && (
        <CopyButton
          text={value}
          variant="ghost"
          className="w-8 h-8 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 transition-opacity"
          iconClassName="w-4 h-4"
        />
      )}
      {showArrow && value && (
        <ArrowRight
          className="w-5 h-5 text-muted-foreground group-hover:text-foreground transition-colors shrink-0"
          aria-hidden
        />
      )}
    </div>
  );
}
