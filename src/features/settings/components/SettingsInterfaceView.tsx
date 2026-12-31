import { Monitor, Moon, Sun } from '@/components/icons';
import { useTranslation } from 'react-i18next';

import { Switch } from '@/components/ui/Switch';
import { cn } from '@/lib/utils';
import { LANGUAGES, normalizeLanguage } from '@/lib/languages';
import { changeUiLanguage } from '@/lib/i18n';
import { toast } from 'sonner';
import { useAppStore, type ThemeName } from '@/store/useAppStore';

import { SECTION_HEADING_CLASS, SWITCH_ROW_CLASS } from './settingsStyles';

const THEME_OPTIONS: { value: ThemeName; icon: typeof Sun; labelKey: string }[] = [
  { value: 'light', icon: Sun, labelKey: 'themeLight' },
  { value: 'dark', icon: Moon, labelKey: 'themeDark' },
  { value: 'system', icon: Monitor, labelKey: 'themeSystem' },
];

/**
 * The "Interface and search" page: appearance, language, animations and parameters
 * search. Moved off the main settings screen so the main screen stays
 * navigation, not a scrollable dump of all groups in a row.
 */
export function SettingsInterfaceView() {
  const { t, i18n } = useTranslation();

  const theme = useAppStore((state) => state.theme);
  const setTheme = useAppStore((state) => state.setTheme);
  const language = useAppStore((state) => state.language);
  const setLanguage = useAppStore((state) => state.setLanguage);
  const globalMode = useAppStore((state) => state.globalMode);
  const setGlobalMode = useAppStore((state) => state.setGlobalMode);
  const hideEmptyContacts = useAppStore((state) => state.hideEmptyContacts);
  const setHideEmptyContacts = useAppStore((state) => state.setHideEmptyContacts);
  const animationsEnabled = useAppStore((state) => state.animationsEnabled);
  const setAnimationsEnabled = useAppStore((state) => state.setAnimationsEnabled);
  const showAvatars = useAppStore((state) => state.showAvatars);
  const setShowAvatars = useAppStore((state) => state.setShowAvatars);

  return (
    <div className="flex flex-col gap-5 w-full pb-4">
      <section className="space-y-2.5" aria-labelledby="appearance-heading">
        <h4 id="appearance-heading" className={SECTION_HEADING_CLASS}>
          {t('appearance')}
        </h4>
        <div
          className="bg-input rounded-[16px] p-1.5 flex relative overflow-hidden"
          role="radiogroup"
          aria-label={t('appearance')}
        >
          {THEME_OPTIONS.map(({ value, icon: Icon, labelKey }) => (
            <button
              key={value}
              type="button"
              role="radio"
              aria-checked={theme === value}
              onClick={() => setTheme(value)}
              className={cn(
                'flex-1 flex flex-col items-center justify-center gap-1.5 py-2.5 rounded-[12px] text-[13px] font-medium transition-all outline-none mx-0.5 cursor-pointer',
                theme === value
                  ? 'bg-primary text-primary-foreground shadow-[0_2px_8px_rgba(0,0,0,0.12)]'
                  : 'text-foreground/70 hover:text-foreground hover:bg-black/5 dark:hover:bg-white/10',
              )}
            >
              <Icon className="w-6 h-6" aria-hidden />
              <span className="leading-none">{t(labelKey)}</span>
            </button>
          ))}
        </div>

        <div className={SWITCH_ROW_CLASS}>
          <div className="flex flex-col gap-0.5 pr-4">
            <span className="text-[15px] font-bold text-foreground">{t('showAvatars')}</span>
            <span className="text-[13px] text-muted-foreground leading-snug">{t('showAvatarsDesc')}</span>
          </div>
          <Switch checked={showAvatars} onChange={setShowAvatars} ariaLabel={t('showAvatars')} />
        </div>
      </section>

      <section className="space-y-2.5" aria-labelledby="language-heading">
        <h4 id="language-heading" className={SECTION_HEADING_CLASS}>
          {t('language')}
        </h4>
        <select
          aria-labelledby="language-heading"
          value={language}
          onChange={(event) => setLanguage(normalizeLanguage(event.currentTarget.value))}
          className="w-full bg-input text-foreground rounded-[12px] px-3 py-2.5 text-[14px] cursor-pointer"
        >
          {LANGUAGES.map(({ code, nativeName }) => (
            <option key={code} value={code} lang={code}>
              {nativeName}
            </option>
          ))}
        </select>
        {i18n.resolvedLanguage !== language && (
          <button
            type="button"
            className="text-[13px] text-primary cursor-pointer"
            onClick={() => {
              void changeUiLanguage(language).catch(() => {
                toast.error(`${t('language')}: ${t('settings.loadError')}`, { id: 'language-load-error' });
              });
            }}
          >
            {t('retry')}
          </button>
        )}
      </section>

      <section className="space-y-2.5" aria-labelledby="animations-heading">
        <h4 id="animations-heading" className={SECTION_HEADING_CLASS}>
          {t('animations')}
        </h4>
        <div className={SWITCH_ROW_CLASS}>
          <div className="flex flex-col gap-0.5 pr-4">
            <span className="text-[15px] font-bold text-foreground">{t('enableAnimations')}</span>
            <span className="text-[13px] text-muted-foreground leading-snug">{t('enableAnimationsDesc')}</span>
          </div>
          <Switch checked={animationsEnabled} onChange={setAnimationsEnabled} ariaLabel={t('enableAnimations')} />
        </div>
      </section>

      <section className="space-y-2.5" aria-labelledby="search-params-heading">
        <h4 id="search-params-heading" className={SECTION_HEADING_CLASS}>
          {t('settings.searchParams')}
        </h4>
        <div className={SWITCH_ROW_CLASS}>
          <div className="flex flex-col gap-0.5 pr-4">
            <span className="text-[15px] font-bold text-foreground">{t('globalMode')}</span>
            <span className="text-[13px] text-muted-foreground leading-snug">{t('globalModeDesc')}</span>
          </div>
          <Switch checked={globalMode} onChange={setGlobalMode} ariaLabel={t('globalMode')} />
        </div>

        <div className={SWITCH_ROW_CLASS}>
          <div className="flex flex-col gap-0.5 pr-4">
            <span className="text-[15px] font-bold text-foreground">{t('settings.hideEmpty')}</span>
            <span className="text-[13px] text-muted-foreground leading-snug">{t('settings.hideEmptyDesc')}</span>
          </div>
          <Switch checked={hideEmptyContacts} onChange={setHideEmptyContacts} ariaLabel={t('settings.hideEmpty')} />
        </div>
      </section>
    </div>
  );
}
