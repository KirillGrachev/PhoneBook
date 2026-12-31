import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { ContactAnnotationDto, VisibleFavoritesDto } from '@/api/contracts';
import { directoryVisibility } from '@/api/directoryVisibility';
import {
  mutateOwnedAnnotation,
  useContactAnnotation,
  useVisibleFavorites,
} from '@/features/contacts/hooks/useAnnotations';
import { useVcard } from '@/features/contacts/hooks/useContactData';
import { useAppStore } from '@/store/useAppStore';

const { contact, favoriteList, mutate, generate, desktop } = vi.hoisted(() => ({
  contact: vi.fn(),
  favoriteList: vi.fn(),
  mutate: vi.fn(),
  generate: vi.fn(),
  desktop: { enabled: false },
}));
vi.mock(import('@/api/backend'), async (importOriginal) => ({
  ...(await importOriginal()),
  isTauri: () => desktop.enabled,
}));
vi.mock(import('@/api/directory'), async (importOriginal) => ({
  ...(await importOriginal()),
  annotationApi: { contact, favorites: favoriteList, set: mutate },
  vcardApi: { generate },
}));

vi.mock('@/lib/devlog', () => ({ devLog: vi.fn() }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((yes) => {
    resolve = yes;
  });
  return { promise, resolve };
}

function fixture() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  }
  return { client, Wrapper };
}

let epoch = 10000;
async function enterNative() {
  desktop.enabled = false;
  useAppStore.setState({
    testMode: false,
    savedContactIds: ['synthetic'],
    emailOverrides: { synthetic: 'legacy@example.invalid' },
  });
  desktop.enabled = true;
  await directoryVisibility.probe(async () => ({ epoch: String(++epoch), available: true }));
}

function rotate(available = true) {
  act(() => directoryVisibility.observe({ epoch: String(++epoch), available }));
}

afterEach(() => {
  cleanup();
  desktop.enabled = false;
  directoryVisibility.fail();
  useAppStore.setState({ testMode: false, savedContactIds: [], emailOverrides: {} });
  contact.mockReset();
  favoriteList.mockReset();
  mutate.mockReset();
  generate.mockReset();
});

describe('owner-bound native annotations', () => {
  it('discards a late annotation response for the retired directory', async () => {
    await enterNative();
    const old = deferred<ContactAnnotationDto>();
    contact.mockReturnValueOnce(old.promise).mockResolvedValue({ favorite: false, fields: {} });
    const { Wrapper } = fixture();
    const { result } = renderHook(() => useContactAnnotation('synthetic'), { wrapper: Wrapper });
    await waitFor(() => expect(contact).toHaveBeenCalledTimes(1));
    expect(result.current.fields).toEqual({});
    rotate();
    await waitFor(() => expect(contact).toHaveBeenCalledTimes(2));
    await act(async () => old.resolve({ favorite: true, fields: { email: 'retired@example.invalid' } }));
    await waitFor(() => expect(result.current.canEdit).toBe(true));
    expect(result.current.fields).toEqual({});
    expect(result.current.favorite).toBe(false);
  });

  it('masks legacy fields on failed native read, never falling back to GUID-only state', async () => {
    await enterNative();
    contact.mockRejectedValue(new Error('synthetic unavailable'));
    const { Wrapper } = fixture();
    const { result } = renderHook(() => useContactAnnotation('synthetic'), { wrapper: Wrapper });
    await waitFor(() => expect(result.current.unavailable).toBe(true));
    expect(result.current.fields).toEqual({});
    expect(result.current.favorite).toBe(false);
    expect(result.current.canEdit).toBe(false);
  });

  it('shows only native visible favorites and the non-identifying legacy notice', async () => {
    await enterNative();
    favoriteList.mockResolvedValue({ ids: ['current'], legacyRetained: true } satisfies VisibleFavoritesDto);
    const { Wrapper } = fixture();
    const { result } = renderHook(() => useVisibleFavorites(), { wrapper: Wrapper });
    await waitFor(() => expect(result.current.ids).toEqual(['current']));
    expect(result.current.legacyRetained).toBe(true);
    rotate(false);
    expect(result.current.ids).toEqual([]);
    expect(result.current.legacyRetained).toBe(false);
  });

  it('uses the exact public epoch and commits only a current mutation response', async () => {
    await enterNative();
    const snapshot = directoryVisibility.getSnapshot();
    const { client } = fixture();
    client.setQueryData(['visible-favorites', snapshot.generation], { ids: [], legacyRetained: true });
    mutate.mockResolvedValue({ favorite: true, fields: { email: 'current@example.invalid' } });
    await expect(
      mutateOwnedAnnotation(client, 'synthetic', { kind: 'favorite', value: true }, snapshot),
    ).resolves.toMatchObject({ favorite: true });
    expect(mutate).toHaveBeenCalledWith('synthetic', snapshot.epoch, { kind: 'favorite', value: true });
    expect(client.getQueryData(['visible-favorites', snapshot.generation])).toEqual({
      ids: ['synthetic'],
      legacyRetained: true,
    });
    expect(client.getQueryData(['contact-annotation', 'synthetic', snapshot.generation])).toMatchObject({
      favorite: true,
    });
  });

  it('never restores retired mutation data and rejects queued old-epoch changes', async () => {
    await enterNative();
    const snapshot = directoryVisibility.getSnapshot();
    const { client } = fixture();
    const old = deferred<ContactAnnotationDto>();
    mutate.mockReturnValue(old.promise);
    const first = mutateOwnedAnnotation(
      client,
      'synthetic',
      { kind: 'field', field: 'email', value: 'old@example.invalid' },
      snapshot,
    );
    const firstRejected = expect(first).rejects.toThrow();
    await waitFor(() => expect(mutate).toHaveBeenCalledTimes(1));
    const second = mutateOwnedAnnotation(client, 'synthetic', { kind: 'favorite', value: true }, snapshot);
    const secondRejected = expect(second).rejects.toThrow();
    rotate();
    old.resolve({ favorite: false, fields: { email: 'old@example.invalid' } });
    await firstRejected;
    await secondRejected;
    expect(mutate).toHaveBeenCalledTimes(1);
    expect(client.getQueryData(['contact-annotation', 'synthetic', snapshot.generation])).toBeUndefined();
  });

  it('keeps synthetic demo fields and IDs separate from the live directory', async () => {
    desktop.enabled = false;
    useAppStore.setState({
      testMode: true,
      savedContactIds: ['synthetic'],
      emailOverrides: { synthetic: 'demo@example.invalid' },
    });
    desktop.enabled = true;
    await directoryVisibility.probe(async () => ({ epoch: String(++epoch), available: true }));
    const { Wrapper } = fixture();
    const { result } = renderHook(
      () => ({ annotation: useContactAnnotation('synthetic'), favorites: useVisibleFavorites() }),
      { wrapper: Wrapper },
    );
    expect(result.current.annotation.fields.email).toBe('demo@example.invalid');
    expect(result.current.favorites.ids).toEqual(['synthetic']);
    expect(contact).not.toHaveBeenCalled();
    contact.mockResolvedValue({ favorite: false, fields: {} });
    favoriteList.mockResolvedValue({ ids: [], legacyRetained: false });
    act(() => useAppStore.setState({ testMode: false }));
    await waitFor(() => expect(result.current.annotation.canEdit).toBe(true));
    expect(result.current.annotation.fields).toEqual({});
    expect(result.current.favorites.ids).toEqual([]);
  });

  it('does not show an old vCard after fields change even at the same owner epoch', async () => {
    await enterNative();
    const old = deferred<string>();
    const next = deferred<string>();
    generate.mockReturnValueOnce(old.promise).mockReturnValueOnce(next.promise);
    const { result, rerender, unmount } = renderHook(({ person }) => useVcard(person), {
      initialProps: { person: { id: 'synthetic', fullName: 'Synthetic', email: 'old@example.invalid' } },
    });
    await waitFor(() => expect(generate).toHaveBeenCalledTimes(1));
    rerender({ person: { id: 'synthetic', fullName: 'Synthetic', email: 'new@example.invalid' } });
    expect(result.current).toBe('');
    await waitFor(() => expect(generate).toHaveBeenCalledTimes(2));
    await act(async () => old.resolve('old-card'));
    expect(result.current).toBe('');
    await act(async () => next.resolve('new-card'));
    expect(result.current).toBe('new-card');
    unmount();
    expect(generate).toHaveBeenCalledTimes(2);
  });
});
