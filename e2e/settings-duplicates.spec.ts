import { expect, test, type Page } from '@playwright/test';
import type { DirectoryVisibilityDto, DuplicatesPreviewDto } from '../src/api/contracts';

const config = {
  theme: 'light',
  language: 'ru',
  globalMode: false,
  savedContactIds: [],
  ldapConfigs: [
    {
      organization: 'TestOrg',
      ldapUrl: 'ldap://dc.test',
      baseDn: 'DC=test',
      bindDn: null,
      useStartTls: false,
      allowInvalidTls: false,
      useIntegratedAuth: true,
      hasPassword: false,
    },
  ],
  testMode: false,
  animationsEnabled: false,
  showAvatars: true,
  syncIntervalHours: 24,
  ldapConnectTimeoutSecs: 15,
  ldapOperationTimeoutSecs: 30,
  hideEmptyContacts: true,
  emailOverrides: {},
  orgGroups: [],
  enterpriseGroupId: null,
  externalPhonebookPath: null,
  externalPhonebookPaths: [],
  externalPhonebookEnabled: false,
  externalPhonebookIntervals: {},
  externalHideAdDuplicates: true,
  managed: false,
  managedProfile: null,
  managedRevision: null,
  version: '0.2.28',
};

const preview: DuplicatesPreviewDto = {
  groups: 155,
  removable: 155,
  removableNames: [
    'Иванов Иван',
    'Петров Пётр',
    'Сидоров Сидор',
    'Смирнов Алексей',
    'Кузнецов Дмитрий',
    'Васильев Василий',
  ],
};

async function mockTauri(page: Page, previewOverride = preview) {
  await page.addInitScript(
    ({ config, preview, initialVisibility }) => {
      let visibility = initialVisibility;
      localStorage.setItem('phonebook-language-user', '1');
      let callbackId = 1;
      let eventId = 1;
      const callbacks = new Map<number, unknown>();
      const listeners = new Map<number, { event: string; handler: number }>();
      const windowMock = window as unknown as Record<string, unknown>;
      windowMock.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
        unregisterListener(event: string, id: number) {
          const listener = listeners.get(id);
          if (listener?.event === event) {
            callbacks.delete(listener.handler);
            listeners.delete(id);
          }
        },
      };
      windowMock.__testDirectoryVisibility = (next: DirectoryVisibilityDto) => {
        visibility = next;
        for (const [id, listener] of listeners) {
          if (listener.event !== 'directory-visibility') continue;
          const callback = callbacks.get(listener.handler);
          if (typeof callback === 'function') callback({ event: listener.event, id, payload: visibility });
        }
      };
      windowMock.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
        transformCallback(callback: unknown) {
          const id = callbackId++;
          callbacks.set(id, callback);
          return id;
        },
        unregisterCallback(id: number) {
          callbacks.delete(id);
        },
        async invoke(command: string, args?: Record<string, unknown>) {
          switch (command) {
            case 'load_config':
            case 'save_config':
              return config;
            case 'get_directory_visibility':
              return visibility;
            case 'preview_duplicate_contacts':
              if (!visibility.available) throw new Error('Directory verification required');
              await new Promise((resolve) => setTimeout(resolve, 100));
              return preview;
            case 'deduplicate_contacts':
              if (!visibility.available || args?.visibilityEpoch !== visibility.epoch) {
                throw new Error('Stale directory generation');
              }
              sessionStorage.setItem('test-dedup-epoch', visibility.epoch);
              return preview.removable;
            case 'count_contacts':
              return 1000;
            case 'list_organizations':
              return ['TestOrg'];
            case 'search_contacts':
              return { items: [], total: 0 };
            case 'get_sync_status':
              return { visibilityEpoch: visibility.epoch, running: false, organizations: [] };
            case 'get_visible_favorites':
              return { ids: [], legacyRetained: false };
            case 'plugin:event|listen': {
              if (typeof args?.event !== 'string' || typeof args.handler !== 'number') {
                throw new Error('Invalid event registration');
              }
              const id = eventId++;
              listeners.set(id, { event: args.event, handler: args.handler });
              return id;
            }
            case 'frontend_log':
              return null;
            default:
              if (command === 'plugin:window|is_maximized') return false;
              if (command.startsWith('plugin:')) return null;
              return null;
          }
        },
      };
    },
    {
      config,
      preview: previewOverride,
      initialVisibility: { epoch: '42', available: true } satisfies DirectoryVisibilityDto,
    },
  );
}

test.use({ viewport: { width: 1280, height: 800 }, colorScheme: 'light' });

test('duplicate cleanup keeps the settings scroll position and lists real removable records', async ({ page }) => {
  await mockTauri(page);
  await page.goto('/#/settings?view=ad');

  const checkButton = page.getByRole('button', { name: 'Найти и убрать' });
  await expect(checkButton).toBeVisible();
  await expect(checkButton).toBeEnabled();

  const scroller = page.locator('[role="dialog"] .overflow-y-auto');
  await scroller.evaluate((node) => {
    node.scrollTop = node.scrollHeight;
  });
  const scrollBefore = await scroller.evaluate((node) => node.scrollTop);
  expect(scrollBefore).toBeGreaterThan(0);

  await checkButton.click();

  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Будут удалены:');
  await expect(dialog).toContainText(
    'Иванов Иван, Петров Пётр, Сидоров Сидор, Смирнов Алексей, Кузнецов Дмитрий, Васильев Василий',
  );
  await expect(dialog).toContainText('и ещё 149');
  await expect(dialog).not.toContainText('Примеры:');

  // The settings page must not jump to the top when the dialog opens.
  await expect.poll(() => scroller.evaluate((node) => node.scrollTop)).toBe(scrollBefore);

  await page.getByRole('button', { name: 'Отмена' }).click();
  await expect(dialog).toBeHidden();
  expect(await page.evaluate(() => sessionStorage.getItem('test-dedup-epoch'))).toBeNull();
  await expect.poll(() => scroller.evaluate((node) => node.scrollTop)).toBe(scrollBefore);
});

test('duplicate dialog lists every name when there are seven or fewer records', async ({ page }) => {
  await mockTauri(page, {
    groups: 3,
    removable: 3,
    removableNames: ['Иванов Иван', 'Петров Пётр', 'Сидоров Сидор'],
  });
  await page.goto('/#/settings?view=ad');
  await page.getByRole('button', { name: 'Найти и убрать' }).click();

  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Будут удалены: Иванов Иван, Петров Пётр, Сидоров Сидор');
  await expect(dialog).not.toContainText('и ещё');
  await dialog.getByRole('button', { name: 'Убрать' }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem('test-dedup-epoch'))).toBe('42');
});

test('visibility retirement closes duplicate confirmation and blocks stale cleanup', async ({ page }) => {
  await mockTauri(page);
  await page.goto('/#/settings?view=ad');
  const checkButton = page.getByRole('button', { name: 'Найти и убрать' });
  await checkButton.click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toBeVisible();
  await page.evaluate(() => {
    const retire = (window as unknown as { __testDirectoryVisibility: (value: DirectoryVisibilityDto) => void })
      .__testDirectoryVisibility;
    retire({ epoch: '43', available: false });
  });
  await expect(dialog).toBeHidden();
  await expect(checkButton).toBeDisabled();
  expect(await page.evaluate(() => sessionStorage.getItem('test-dedup-epoch'))).toBeNull();
});
