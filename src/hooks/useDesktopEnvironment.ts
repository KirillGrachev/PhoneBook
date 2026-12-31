import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { getCurrentWindow } from '@tauri-apps/api/window';

import { isTauri } from '@/api/backend';
import { systemApi } from '@/api/directory';

/** Show the window at startup and keep native tray labels in the active UI language. */
export function useDesktopEnvironment(): void {
  const { t, i18n } = useTranslation();
  const trayQueue = useRef(Promise.resolve());

  useEffect(() => {
    if (!isTauri()) return;
    const show = async () => {
      try {
        const window = getCurrentWindow();
        await window.show();
        await window.setFocus();
      } catch (error) {
        console.warn('[desktop] failed to show window', error);
      }
    };
    void show();
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    const open = t('tray.open');
    const quit = t('tray.quit');
    const update = async () => {
      if (cancelled) return;
      try {
        await systemApi.updateTrayMenu(open, quit);
      } catch (error) {
        console.warn('[desktop] failed to update tray menu', error);
      }
    };
    trayQueue.current = trayQueue.current.then(update, update);
    return () => {
      cancelled = true;
    };
  }, [t, i18n.language]);
}
