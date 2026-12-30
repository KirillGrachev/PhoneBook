import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { toast } from 'sonner';
import type { ContactsPage } from '@/services/ContactsService';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { useContactsList } from '@/features/contacts/hooks/useContactsList';
import { MockContactsService } from '@/services/MockContactsService';
import type { Contact } from '@/types';
import { useAppStore } from '@/store/useAppStore';

const service = new MockContactsService();

function makeWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  };
}

afterEach(() => {
  vi.restoreAllMocks();
  useAppStore.setState({ testMode: false });
});

describe('useContactsList: локальный поиск и пагинация', () => {
  it('фильтрует избранное по строке и отдаёт точный total', async () => {
    useAppStore.setState({ testMode: true });
    const all = await service.search({ activeTab: 'global' });
    const saved = all.contacts.slice(0, 5);
    const savedIds = saved.map((contact) => contact.id);
    const token = saved[0].fullName.split(/\s+/)[0];

    const { result } = renderHook(() => useContactsList('local', token, null, savedIds, null), {
      wrapper: makeWrapper(),
    });

    await waitFor(() => expect(result.current.isLoading).toBe(false), { timeout: 3000 });
    expect(result.current.total).toBeGreaterThan(0);
    expect(result.current.total).toBe(result.current.contacts.length);
    expect(result.current.contacts.every((contact) => savedIds.includes(contact.id))).toBe(true);
  });

  it('does not load the whole directory without a query or filter', async () => {
    useAppStore.setState({ testMode: true });
    const { result } = renderHook(() => useContactsList('global', '', null, [], null), {
      wrapper: makeWrapper(),
    });

    await waitFor(() => expect(result.current.isLoading).toBe(false), { timeout: 3000 });
    expect(result.current.contacts).toEqual([]);
    expect(result.current.total).toBe(0);
    expect(result.current.isSearchPending).toBe(false);
  });

  it('flags the search as pending until the current input settles', async () => {
    useAppStore.setState({ testMode: true });
    const { result, rerender } = renderHook(({ search }) => useContactsList('global', search, null, [], null), {
      wrapper: makeWrapper(),
      initialProps: { search: '' },
    });

    // A fresh term is pending immediately: the debounce has not fired yet, so
    // the UI must keep the "Start searching" hint rather than flash "No matches".
    rerender({ search: 'Иванов' });
    expect(result.current.isSearchPending).toBe(true);

    // Once the query for the term settles, pending clears regardless of result.
    await waitFor(() => expect(result.current.isSearchPending).toBe(false), { timeout: 3000 });
    expect(result.current.isLoading).toBe(false);
  });
});

describe('saved-contact set reuse', () => {
  it('loads one bounded set for fuzzy terms, refreshes on contact invalidation, and pages an empty query', async () => {
    useAppStore.setState({ testMode: true });
    const rows: Contact[] = Array.from({ length: 1002 }, (_, index) => ({
      id: `saved-${index.toString().padStart(4, '0')}`,
      fullName: index === 1001 ? 'Beta Name' : 'Alpha Name',
      email: `demo${index}@example.invalid`,
    }));
    const savedIds = rows.map((contact) => contact.id);
    let generation = '1';
    const search = vi
      .spyOn(MockContactsService.prototype, 'search')
      .mockImplementation(async ({ offset = 0, limit = 300, savedIds: selected }) => {
        const allowed = new Set(selected ?? []);
        const matching = rows.filter((contact) => allowed.has(contact.id));
        return {
          contacts: matching.slice(offset, offset + limit),
          total: matching.length,
          directoryGeneration: generation,
        };
      });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    const { result, rerender } = renderHook(({ term, ids }) => useContactsList('local', term, null, ids), {
      wrapper,
      initialProps: { term: 'alpha', ids: savedIds },
    });
    await waitFor(() => expect(result.current.total).toBe(1001));
    expect(result.current.hasNextPage).toBe(false);
    expect(search.mock.calls.map(([query]) => query.offset)).toEqual([0, 1000]);
    rerender({ term: 'beta', ids: savedIds });
    await waitFor(() => expect(result.current.total).toBe(1));
    expect(result.current.contacts[0].id).toBe(savedIds[1001]);
    expect(search).toHaveBeenCalledTimes(2);
    act(() => result.current.fetchNextPage());
    expect(search).toHaveBeenCalledTimes(2);
    rows[1001] = { ...rows[1001], fullName: 'Beta Updated' };
    generation = '2';
    await act(async () => {
      await client.invalidateQueries({ queryKey: ['contacts'] });
    });
    await waitFor(() => expect(result.current.contacts[0].fullName).toBe('Beta Updated'));
    expect(search).toHaveBeenCalledTimes(4);
    const remaining = savedIds.slice(0, -1);
    rerender({ term: 'beta', ids: remaining });
    await waitFor(() => expect(result.current.total).toBe(0));
    await waitFor(() => expect(result.current.isLoading).toBe(false));
    expect(result.current.isError).toBe(false);
    expect(search).toHaveBeenCalledTimes(6);
    rerender({ term: '', ids: remaining });
    await waitFor(() => expect(result.current.contacts.length).toBe(300));
    expect(result.current.total).toBe(1001);
    expect(result.current.hasNextPage).toBe(true);
    expect(search.mock.calls.at(-1)?.[0]).toMatchObject({ limit: 300, offset: 0 });
    // A same-size update between pages must not append a mixed snapshot.
    generation = '3';
    act(() => result.current.fetchNextPage());
    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.contacts).toHaveLength(300);
    expect(result.current.error).toMatchObject({ code: 'FAVORITES_CHANGED' });
    act(() => result.current.refetch());
    await waitFor(() => expect(result.current.isError).toBe(false));
    await waitFor(() => expect(result.current.isFetching).toBe(false));
    act(() => result.current.fetchNextPage());
    await waitFor(() => expect(result.current.contacts).toHaveLength(600));
    rerender({ term: '', ids: [savedIds[1000]] });
    // A changed favorite selection never uses the previous pages as placeholder data.
    expect(result.current.contacts.every((contact) => contact.id === savedIds[1000])).toBe(true);
    await waitFor(() => expect(result.current.contacts).toHaveLength(1));
    expect(result.current.contacts[0].id).toBe(savedIds[1000]);
  });
});

describe('independent directory searches', () => {
  it('cancels the superseded observer without storing or retrying its late result', async () => {
    useAppStore.setState({ testMode: true });
    let resolveOld!: (page: ContactsPage) => void;
    const old = new Promise<ContactsPage>((resolve) => {
      resolveOld = resolve;
    });
    const newest = { contacts: [{ id: 'new', fullName: 'New Result' }], total: 1 };
    const search = vi
      .spyOn(MockContactsService.prototype, 'search')
      .mockImplementation(({ search }) => (search === 'old' ? old : Promise.resolve(newest)));
    const errorToast = vi.spyOn(toast, 'error');
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    const { result, rerender } = renderHook(({ term }) => useContactsList('global', term, null, []), {
      wrapper,
      initialProps: { term: 'old' },
    });
    await waitFor(() => expect(search).toHaveBeenCalledTimes(1));
    const signal = search.mock.calls[0][0].signal;
    expect(signal?.aborted).toBe(false);
    const oldKey = client.getQueryCache().findAll({ queryKey: ['contacts', 'search'] })[0].queryKey;
    rerender({ term: 'new' });
    await waitFor(() => expect(result.current.contacts).toEqual(newest.contacts));
    expect(signal?.aborted).toBe(true);
    await act(async () => {
      resolveOld({ contacts: [{ id: 'old', fullName: 'Old Result' }], total: 1 });
      await old;
    });
    expect(client.getQueryData(oldKey)).toBeUndefined();
    expect(result.current.contacts).toEqual(newest.contacts);
    expect(result.current.isError).toBe(false);
    expect(errorToast).not.toHaveBeenCalled();
    expect(search).toHaveBeenCalledTimes(2);
  });
});
