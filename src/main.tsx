import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { HashRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';

import App from '@/App';
import { ErrorBoundary } from '@/components/ErrorBoundary';
import { ApiError, isTauri } from '@/api/backend';
import i18n, { changeUiLanguage } from '@/lib/i18n';
import { toast } from 'sonner';
import { flushConfigSave, preloadLanguage } from '@/store/configStorage';
import { APP_STORAGE_NAME } from '@/store/useAppStore';
import { normalizeLanguage } from '@/lib/languages';

import '@/index.css';

// Debounced config saving (400 ms) must make it in time on close:
// reset the pending tail on beforeunload (best-effort: IPC is asynchronous,
// but closing the user window usually survives this race).
window.addEventListener('beforeunload', () => {
  void flushConfigSave();
});

// Axe-core: accessibility audit only in dev.
if (import.meta.env.DEV) {
  void Promise.all([import('@axe-core/react'), import('react'), import('react-dom')]).then(([axe, React, ReactDOM]) => {
    axe.default(React.default ?? React, ReactDOM, 1000);
  });
}

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
      staleTime: 60_000,
      /**
       * Backend errors are deterministic (configuration/AD availability) —
       * automatic retries only get in the way; unknown errors are retried.
       */
      retry: (failureCount, error) => (error instanceof ApiError ? false : failureCount < 2),
    },
  },
});

async function bootstrap(): Promise<void> {
  // The window is hidden until React renders, so load the saved language
  // before the splash screen to avoid showing the default language first.
  let savedLanguage: string | null = null;
  if (isTauri()) {
    savedLanguage = await preloadLanguage();
  } else {
    try {
      const saved = JSON.parse(localStorage.getItem(APP_STORAGE_NAME) ?? 'null') as {
        state?: { language?: unknown };
      } | null;
      if (saved?.state) savedLanguage = normalizeLanguage(saved.state.language);
    } catch {
      /* An unreadable demo preference must not prevent startup. */
    }
  }
  if (savedLanguage) {
    try {
      await changeUiLanguage(savedLanguage);
    } catch {
      // A damaged bundle must not prevent startup or erase the saved preference.
      console.error('[i18n] failed to preload bundled language');
      toast.error(`${i18n.t('language')}: ${i18n.t('settings.loadError')}`, { id: 'language-load-error' });
    }
  }

  const rootElement = document.getElementById('root');
  if (!rootElement) {
    throw new Error('Root element #root not found');
  }

  createRoot(rootElement).render(
    <StrictMode>
      <ErrorBoundary>
        <QueryClientProvider client={queryClient}>
          <HashRouter>
            <App />
          </HashRouter>
        </QueryClientProvider>
      </ErrorBoundary>
    </StrictMode>,
  );
}

void bootstrap();
