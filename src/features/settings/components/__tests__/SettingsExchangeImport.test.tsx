import { fireEvent, render, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { toast } from 'sonner';

import { MAX_EXCHANGE_FILE_BYTES } from '@/lib/exchangeFile';
import { flushConfigSave } from '@/store/configStorage';
import { useAppStore } from '@/store/useAppStore';

import { SettingsGroupsView } from '../SettingsGroupsView';
import { SettingsTransferView } from '../SettingsTransferView';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: { reason?: string }) => (values?.reason ? values.reason : key),
  }),
}));

vi.mock('sonner', () => ({
  toast: { error: vi.fn(), success: vi.fn() },
}));

const mode = vi.hoisted(() => ({ desktop: true }));

vi.mock(import('@/api/backend'), async (importOriginal) => ({
  ...(await importOriginal()),
  isTauri: () => mode.desktop,
}));

const parseConfigFile = vi.fn();
const parseOrgGroupsFile = vi.fn();

vi.mock('@/api/directory', () => ({
  configApi: {
    parseConfigFile: (...args: unknown[]) => parseConfigFile(...args),
    parseOrgGroupsFile: (...args: unknown[]) => parseOrgGroupsFile(...args),
  },
}));

vi.mock('@/hooks/useDirectory', () => ({
  useOrganizations: () => ({ data: [] }),
  useContactCount: () => ({ data: 0 }),
}));

vi.mock('@/store/configStorage', () => ({
  configStorage: {
    getItem: async () => null,
    setItem: async () => {},
    removeItem: async () => {},
  },
  flushConfigSave: vi.fn(),
}));

describe('settings exchange imports', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({ orgGroups: [], ldapConfigs: [], enterpriseGroupId: null });
  });

  it.each([
    ['desktop configuration', SettingsTransferView, true],
    ['desktop organization groups', SettingsGroupsView, true],
    ['browser configuration', SettingsTransferView, false],
    ['browser organization groups', SettingsGroupsView, false],
  ] as const)('rejects an oversized %s file before reading or invoking Rust', async (_label, View, desktop) => {
    mode.desktop = desktop;
    const client = new QueryClient();
    const { container } = render(
      <QueryClientProvider client={client}>
        <View />
      </QueryClientProvider>,
    );

    // Simulate a very large selected file without allocating it in the test.
    const file = new File([], 'oversized.json', { type: 'application/json' });
    Object.defineProperty(file, 'size', { value: MAX_EXCHANGE_FILE_BYTES + 1 });
    file.text = vi.fn();
    file.arrayBuffer = vi.fn();
    const picker = container.querySelector<HTMLInputElement>('input[type="file"]');
    if (!picker) throw new Error('Missing exchange file picker');
    fireEvent.change(picker, { target: { files: [file] } });

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith('settings.exchangeFileTooLarge', expect.any(Object)));
    expect(file.text).not.toHaveBeenCalled();
    expect(file.arrayBuffer).not.toHaveBeenCalled();
    expect(parseConfigFile).not.toHaveBeenCalled();
    expect(parseOrgGroupsFile).not.toHaveBeenCalled();
    expect(flushConfigSave).not.toHaveBeenCalled();
    expect(useAppStore.getState().orgGroups).toEqual([]);
  });
});
