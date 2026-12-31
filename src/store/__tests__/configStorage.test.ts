import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { AppConfigDto } from '@/api/contracts';

const GROUPS = [{ id: 'g1', name: 'Группа', orgs: ['АО Комбинат'] }];

// The storage module keeps load/save state at module scope, so each test needs
// a fresh instance: resetModules + dynamic imports re-run the mock factories.
vi.mock('sonner', () => ({
  toast: { error: vi.fn(), success: vi.fn() },
}));

const { beginDirectoryMutation, releaseQuarantine } = vi.hoisted(() => {
  const releaseQuarantine = vi.fn();
  return { releaseQuarantine, beginDirectoryMutation: vi.fn(() => releaseQuarantine) };
});
vi.mock('@/api/directoryVisibility', () => ({ beginDirectoryMutation }));

vi.mock('@/api/directory', () => ({
  configApi: {
    load: vi.fn(async () => ({
      theme: 'system',
      language: 'ru',
      globalMode: false,
      testMode: false,
      animationsEnabled: true,
      syncIntervalHours: 24,
      hideEmptyContacts: true,
      emailOverrides: {},
      ldapConfigs: [],
      savedContactIds: [],
      orgGroups: GROUPS,
      enterpriseGroupId: 'g1',
    })),
    save: vi.fn(async () => ({})),
  },
}));

import { configStorage, preloadLanguage } from '@/store/configStorage';

/**
 * The storage keeps load/save state at module scope, so tests that change mock
 * behavior need a fresh instance: resetModules re-runs the mock factories, and
 * sonner is imported after the storage module so both share one toast instance.
 */
async function freshModules() {
  vi.resetModules();
  const directory = await import('@/api/directory');
  const storage = await import('@/store/configStorage');
  const sonner = await import('sonner');
  return {
    configApi: directory.configApi,
    configStorage: storage.configStorage,
    flushConfigSave: storage.flushConfigSave,
    toast: sonner.toast,
  };
}

describe('configStorage: гидрация', () => {
  it('возвращает группы организаций и отметку вкладки предприятия', async () => {
    const raw = await configStorage.getItem('phonebook-storage');
    expect(raw).not.toBeNull();
    const parsed = JSON.parse(raw as string) as { state: Record<string, unknown> };
    // Regression: without these keys hydration overwrote groups with the default on
    // every restart, despite being stored in config.json.
    expect(parsed.state.orgGroups).toEqual(GROUPS);
    expect(parsed.state.enterpriseGroupId).toBe('g1');
    // Regression: the WebView profile cleanup removes localStorage; the saved
    // language must come from config.json, not from a deleted marker.
    expect(parsed.state.language).toBe('ru');
  });

  it('preloads the saved language before the first render', async () => {
    await expect(preloadLanguage()).resolves.toBe('ru');
  });
});

describe('configStorage: load failures and save serialization', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('recovers from a transient load failure instead of falling back to defaults', async () => {
    const { configApi, configStorage } = await freshModules();
    await vi.runAllTimersAsync();
    vi.mocked(configApi.load).mockClear();
    vi.mocked(configApi.load).mockRejectedValueOnce(new Error('ipc down'));

    const pending = configStorage.getItem('phonebook-storage');
    await vi.runAllTimersAsync();
    const raw = await pending;

    expect(raw).not.toBeNull();
    expect(configApi.load).toHaveBeenCalledTimes(2);
    const parsed = JSON.parse(raw as string) as { state: { language: string; orgGroups: unknown } };
    expect(parsed.state.language).toBe('ru');
    expect(parsed.state.orgGroups).toEqual(GROUPS);
  });

  it('suppresses saving after a persistent load failure', async () => {
    const { configApi, configStorage, flushConfigSave, toast } = await freshModules();
    await vi.runAllTimersAsync();
    vi.mocked(configApi.load).mockClear();
    vi.mocked(configApi.load).mockRejectedValue(new Error('ipc down'));

    const pending = configStorage.getItem('phonebook-storage');
    await vi.runAllTimersAsync();
    await expect(pending).resolves.toBeNull();

    expect(configApi.load).toHaveBeenCalledTimes(3);
    expect(toast.error).toHaveBeenCalledWith('Failed to load settings', { id: 'config-load-error' });

    await configStorage.setItem('phonebook-storage', JSON.stringify({ state: { syncIntervalHours: 10 } }));
    await flushConfigSave();
    expect(configApi.save).not.toHaveBeenCalled();
  });

  it('serializes queued saves so the newer one never lands first', async () => {
    const { configApi, configStorage, flushConfigSave } = await freshModules();
    let releaseGate!: () => void;
    const gate = new Promise<void>((resolve) => {
      releaseGate = resolve;
    });
    const savedIntervals: number[] = [];
    vi.mocked(configApi.save).mockImplementation(async (config) => {
      savedIntervals.push(config.syncIntervalHours);
      if (savedIntervals.length === 1) {
        await gate;
      }
      return {} as AppConfigDto;
    });

    await configStorage.setItem('phonebook-storage', JSON.stringify({ state: { syncIntervalHours: 10 } }));
    await vi.advanceTimersByTimeAsync(400);
    expect(configApi.save).toHaveBeenCalledTimes(1);

    await configStorage.setItem('phonebook-storage', JSON.stringify({ state: { syncIntervalHours: 20 } }));
    await vi.advanceTimersByTimeAsync(400);
    expect(configApi.save).toHaveBeenCalledTimes(1);

    releaseGate();
    await flushConfigSave();
    expect(savedIntervals).toEqual([10, 20]);
  });
});

describe('owner-affecting debounced configuration changes', () => {
  const baseOrg = {
    organization: 'Synthetic',
    ldapUrl: 'ldaps://old.example.invalid',
    baseDn: 'dc=example,dc=invalid',
    bindDn: null,
    useStartTls: false,
    allowInvalidTls: false,
    useIntegratedAuth: true,
    hasPassword: false,
  };

  beforeEach(() => {
    vi.useFakeTimers();
    beginDirectoryMutation.mockClear();
    releaseQuarantine.mockClear();
  });
  afterEach(() => vi.useRealTimers());

  async function setup() {
    const modules = await freshModules();
    vi.mocked(modules.configApi.load).mockResolvedValue({
      ldapConfigs: [baseOrg],
      orgGroups: [],
      savedContactIds: [],
      testMode: false,
      language: 'en',
      externalPhonebookPaths: [],
      externalPhonebookEnabled: false,
      externalHideAdDuplicates: true,
    } as unknown as AppConfigDto);
    const loaded = await modules.configStorage.getItem('phonebook-storage');
    const storage = JSON.parse(loaded as string) as { state: AppConfigDto };
    const set = (patch: Partial<AppConfigDto>) =>
      modules.configStorage.setItem('phonebook-storage', JSON.stringify({ state: { ...storage.state, ...patch } }));
    const savedConfig = (request: Parameters<typeof modules.configApi.save>[0]): AppConfigDto => ({
      ...storage.state,
      ...request,
      ldapConfigs: request.ldapConfigs.map((org) => ({ ...org, bindDn: org.bindDn ?? null, hasPassword: false })),
    });
    return { ...modules, set, savedConfig };
  }

  it('does not quarantine unrelated language and theme changes', async () => {
    const { configApi, set, flushConfigSave, savedConfig } = await setup();
    vi.mocked(configApi.save).mockImplementation(async (request) => savedConfig(request));
    await set({ language: 'fr', theme: 'dark' });
    await flushConfigSave();
    expect(beginDirectoryMutation).not.toHaveBeenCalled();
  });

  it('holds quarantine through A to B to A until the latest queued save succeeds', async () => {
    const { configApi, set, flushConfigSave, savedConfig } = await setup();
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => {
      finish = resolve;
    });
    vi.mocked(configApi.save)
      .mockImplementationOnce(async (request) => {
        await pending;
        return savedConfig(request);
      })
      .mockImplementation(async (request) => savedConfig(request));
    await set({ ldapConfigs: [{ ...baseOrg, ldapUrl: 'ldaps://new.example.invalid' }] });
    expect(beginDirectoryMutation).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(400);
    await set({ ldapConfigs: [baseOrg] });
    expect(releaseQuarantine).not.toHaveBeenCalled();
    finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(releaseQuarantine).not.toHaveBeenCalled();
    await flushConfigSave();
    expect(releaseQuarantine).toHaveBeenCalledTimes(1);
  });

  it('stays closed after a failed owner-affecting save, then recovers on a later successful save', async () => {
    const { configApi, set, flushConfigSave, savedConfig } = await setup();
    vi.mocked(configApi.save)
      .mockRejectedValueOnce(new Error('synthetic failure'))
      .mockImplementation(async (request) => savedConfig(request));
    const ldapConfigs = [{ ...baseOrg, ldapUrl: 'ldaps://new.example.invalid' }];
    await set({ ldapConfigs });
    await flushConfigSave();
    expect(beginDirectoryMutation).toHaveBeenCalledTimes(1);
    expect(releaseQuarantine).not.toHaveBeenCalled();
    await set({ ldapConfigs });
    await flushConfigSave();
    expect(releaseQuarantine).toHaveBeenCalledTimes(1);
  });
});

describe('native config excludes synthetic and legacy GUID maps', () => {
  it('does not hydrate or persist GUID-only contact annotations even if a stale bridge supplies them', async () => {
    const { configApi, configStorage, flushConfigSave } = await freshModules();
    vi.mocked(configApi.load).mockResolvedValue({
      savedContactIds: ['legacy'],
      emailOverrides: { legacy: 'legacy@example.invalid' },
      ldapConfigs: [],
    } as unknown as AppConfigDto);
    const raw = await configStorage.getItem('phonebook-storage');
    expect(JSON.parse(raw as string).state).toMatchObject({ savedContactIds: [], emailOverrides: {} });
    vi.mocked(configApi.save).mockClear();
    vi.mocked(configApi.save).mockResolvedValue({
      ldapConfigs: [],
      orgGroups: [],
      enterpriseGroupId: null,
    } as unknown as AppConfigDto);
    await configStorage.setItem(
      'phonebook-storage',
      JSON.stringify({
        state: { testMode: true, savedContactIds: ['demo'], emailOverrides: { demo: 'demo@example.invalid' } },
      }),
    );
    await flushConfigSave();
    expect(configApi.save).toHaveBeenCalledWith(expect.objectContaining({ savedContactIds: [], emailOverrides: {} }));
  });
});
