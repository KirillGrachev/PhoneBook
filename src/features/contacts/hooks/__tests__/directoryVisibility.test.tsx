import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { directoryVisibility } from '@/api/directoryVisibility';
import { useContactPhoto } from '@/features/contacts/hooks/useContactData';
import { useContactsList } from '@/features/contacts/hooks/useContactsList';
import { useAppStore } from '@/store/useAppStore';
import type { ContactsPage } from '@/services/ContactsService';

const { getPhoto, search, desktop } = vi.hoisted(() => ({
  getPhoto: vi.fn(),
  search: vi.fn(),
  desktop: { enabled: false },
}));
vi.mock(import('@/api/backend'), async (importOriginal) => ({
  ...(await importOriginal()),
  isTauri: () => desktop.enabled,
}));
vi.mock('@/services/ContactsService', () => ({
  getContactsService: () => ({ getPhoto, search }),
  isMockMode: () => false,
}));

function makeWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  };
}

afterEach(() => {
  cleanup();
  desktop.enabled = false;
  directoryVisibility.fail();
  getPhoto.mockReset();
  search.mockReset();
});

describe('directory hooks after ownership change', () => {
  it('does not display a late photo from an old directory generation', async () => {
    useAppStore.setState({ showAvatars: true, testMode: false });
    desktop.enabled = true;
    await directoryVisibility.probe(async () => ({ epoch: '101', available: true }));
    let finish!: (value: string) => void;
    getPhoto
      .mockReturnValueOnce(
        new Promise<string>((resolve) => {
          finish = resolve;
        }),
      )
      .mockResolvedValue(null);
    const { result } = renderHook(() => useContactPhoto('demo-contact'), { wrapper: makeWrapper() });
    await waitFor(() => expect(getPhoto).toHaveBeenCalledTimes(1));
    act(() => directoryVisibility.observe({ epoch: '102', available: true }));
    await act(async () => finish('data:image/png;base64,OLD'));
    await waitFor(() => expect(getPhoto).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(result.current.data).toBeNull());
    expect(result.current.data).not.toBe('data:image/png;base64,OLD');
  });

  it('retains no previous-page names while a new generation loads', async () => {
    desktop.enabled = false;
    useAppStore.setState({ testMode: false });
    desktop.enabled = true;
    await directoryVisibility.probe(async () => ({ epoch: '201', available: true }));
    let finish!: (value: ContactsPage) => void;
    search.mockResolvedValueOnce({ contacts: [{ id: 'old', fullName: 'Old name' }], total: 1 }).mockReturnValueOnce(
      new Promise<ContactsPage>((resolve) => {
        finish = resolve;
      }),
    );
    const { result } = renderHook(() => useContactsList('global', 'name', null, [], null), { wrapper: makeWrapper() });
    await waitFor(() => expect(result.current.contacts[0]?.id).toBe('old'));
    act(() => directoryVisibility.observe({ epoch: '202', available: true }));
    expect(result.current.contacts).toEqual([]);
    await waitFor(() => expect(search).toHaveBeenCalledTimes(2));
    await act(async () => finish({ contacts: [], total: 0 }));
    expect(result.current.contacts).toEqual([]);
  });
});
