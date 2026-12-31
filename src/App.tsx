import { lazy, Suspense, useEffect, useState } from 'react';
import { Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import { AnimatePresence, MotionConfig, motion } from 'motion/react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { toast, Toaster } from 'sonner';
import { useTranslation } from 'react-i18next';
import { Loader2 } from '@/components/icons';

import { isTauri } from '@/api/backend';
import { useQueryClient } from '@tanstack/react-query';
import {
  directoryVisibility,
  startDirectoryVisibilityMonitor,
  useDirectoryVisibility,
} from '@/api/directoryVisibility';
import { DIRECTORY_QUERY_KEYS } from '@/hooks/useSyncStatus';
import { TitleBar } from '@/components/TitleBar';
import { SplashScreen } from '@/components/SplashScreen';
import { PhonebookView } from '@/features/contacts/PhonebookView';

const SettingsPage = lazy(() =>
  import('@/features/settings/SettingsPage').then((module) => ({ default: module.SettingsPage })),
);
import { useContactCount } from '@/hooks/useDirectory';
import { useDesktopEnvironment } from '@/hooks/useDesktopEnvironment';
import { useSyncStatus } from '@/hooks/useSyncStatus';
import { useThemeApplier } from '@/hooks/useThemeApplier';
import i18n, { changeUiLanguage } from '@/lib/i18n';
import { flushConfigSave } from '@/store/configStorage';
import { useAppStore } from '@/store/useAppStore';

/** The root component: providers, hydration, splash and routing. */
export default function App() {
  useDesktopEnvironment();
  const queryClient = useQueryClient();
  const testMode = useAppStore((state) => state.testMode);
  const visibility = useDirectoryVisibility(testMode);

  useEffect(() => {
    const unsubscribe = directoryVisibility.subscribe(() => {
      // Retire every renderer copy before allowing reads in the new generation.
      // No exit animation for old contact cards/portals.
      const state = useAppStore.getState();
      if (useAppStore.persist.hasHydrated() && (state.selectedId || state.selectedOrg || state.selectedGroupId)) {
        useAppStore.setState({ selectedId: null, selectedOrg: null, selectedGroupId: null });
      }
      toast.dismiss();
      for (const key of DIRECTORY_QUERY_KEYS) {
        void queryClient.cancelQueries({ queryKey: [...key] });
        queryClient.removeQueries({ queryKey: [...key] });
      }
    });
    const stop = startDirectoryVisibilityMonitor();
    return () => {
      unsubscribe();
      stop();
    };
  }, [queryClient]);

  const location = useLocation();
  const navigate = useNavigate();

  const theme = useAppStore((state) => state.theme);
  const language = useAppStore((state) => state.language);
  const animationsEnabled = useAppStore((state) => state.animationsEnabled);

  const [isHydrated, setIsHydrated] = useState(false);
  const [showSplash, setShowSplash] = useState(true);

  useThemeApplier(theme);

  // Window close: first we wait for the debounced config save,
  // otherwise the last toggled switch could be lost.
  useEffect(() => {
    if (!isTauri()) {
      return;
    }
    const window = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    void window
      .onCloseRequested(async (event) => {
        event.preventDefault();
        await flushConfigSave();
        await window.destroy();
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => unlisten?.();
  }, []);

  // We disable CSS/Motion animations globally if the user turned them off.
  useEffect(() => {
    document.body.classList.toggle('disable-animations', !animationsEnabled);
  }, [animationsEnabled]);

  // Hydration of the persisted store (in the desktop — reading config.json over IPC).
  useEffect(() => {
    const persist = useAppStore.persist;
    if (persist.hasHydrated()) {
      setIsHydrated(true);
    }
    const unsubscribe = persist.onFinishHydration(() => setIsHydrated(true));
    persist.rehydrate();
    return unsubscribe;
  }, []);

  // UI language follows the saved setting (after hydration and on changes).
  useEffect(() => {
    if (isHydrated && language) {
      void changeUiLanguage(language).catch(() => {
        if (useAppStore.getState().language === language) {
          console.error('[i18n] failed to load bundled language');
          toast.error(`${i18n.t('language')}: ${i18n.t('settings.loadError')}`, { id: 'language-load-error' });
        }
      });
    }
  }, [isHydrated, language]);

  // The splash is shown at least until hydration + a short fade.
  useEffect(() => {
    if (!isHydrated) {
      return;
    }
    const timer = setTimeout(() => setShowSplash(false), 500);
    return () => clearTimeout(timer);
  }, [isHydrated]);

  return (
    // reducedMotion is tied to the app toggle, not to the OS
    // ("user" disabled the toggle: with the system "disable animations"
    // it did not affect anything): the user's explicit choice takes priority over the system one.
    <MotionConfig
      transition={animationsEnabled ? undefined : { duration: 0 }}
      reducedMotion={animationsEnabled ? 'user' : 'always'}
    >
      <AnimatePresence mode="wait">
        {showSplash ? (
          <SplashScreen key="splash" />
        ) : (
          <motion.div
            key="app"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            transition={animationsEnabled ? { duration: 0.3, ease: 'easeInOut' } : { duration: 0 }}
            className="flex flex-col h-[100dvh] w-full bg-background text-foreground overflow-hidden font-sans cursor-default transition-colors duration-300 ease-in-out relative select-none"
          >
            <FirstRunOverlay />

            <header role="banner">
              <TitleBar title="KMAruda PhoneBook" />
            </header>

            <main className="flex-1 overflow-hidden relative flex flex-col min-h-0">
              <Suspense fallback={<div className="flex-1 flex items-center justify-center text-muted-foreground" />}>
                <Routes location={location}>
                  <Route
                    path="/"
                    element={<DirectoryScreen key={visibility.generation} available={visibility.available} />}
                  />
                  <Route path="/settings" element={<SettingsPage onClose={() => navigate('/')} />} />
                  <Route
                    path="*"
                    element={<DirectoryScreen key={visibility.generation} available={visibility.available} />}
                  />
                </Routes>
              </Suspense>

              <Toaster
                key={visibility.generation}
                position="bottom-right"
                theme={theme === 'system' ? 'system' : (theme as 'light' | 'dark')}
                duration={4000}
                closeButton
                richColors
                visibleToasts={3}
                expand={false}
                toastOptions={{
                  className:
                    'border border-border shadow-2xl rounded-lg bg-surface text-foreground text-[0.85rem] font-bold p-4 z-[99999]',
                  style: { fontFamily: 'inherit' },
                }}
              />
            </main>
          </motion.div>
        )}
      </AnimatePresence>
    </MotionConfig>
  );
}

function DirectoryScreen({ available }: { available: boolean }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  if (available) return <PhonebookView />;
  return (
    <div className="flex-1 flex flex-col items-center justify-center gap-4 text-muted-foreground" role="status">
      <p>{t('sync.verificationRequired')}</p>
      <button type="button" className="text-primary underline" onClick={() => navigate('/settings')}>
        {t('settings')}
      </button>
    </div>
  );
}

/**
 * Full-screen progress only for the FIRST sync (the cache is empty).
 * Background syncs do not block work: search runs against the local database,
 * and the status is visible in the header chip (SyncStatusChip).
 */
function FirstRunOverlay() {
  const { t } = useTranslation();
  const testMode = useAppStore((state) => state.testMode);
  const { running, fetched } = useSyncStatus();
  const { data: contactCount } = useContactCount();

  const isFirstRunSync = isTauri() && !testMode && running && (contactCount ?? 0) === 0;
  if (!isFirstRunSync) {
    return null;
  }

  return (
    <div
      className="absolute inset-0 z-[9999] bg-background/90 backdrop-blur-sm flex flex-col items-center justify-center text-foreground"
      role="status"
      aria-live="polite"
    >
      <Loader2 className="w-12 h-12 text-primary animate-spin mb-4" aria-hidden />
      <div className="text-lg font-semibold">{t('sync.firstRun')}</div>
      <div className="text-sm text-muted-foreground mt-2 max-w-[420px] text-center px-6 leading-relaxed">
        {t('sync.firstRunHint')}
      </div>
      {fetched > 0 && (
        <div className="text-sm text-primary font-bold mt-4">{t('sync.progress', { count: fetched })}</div>
      )}
    </div>
  );
}
