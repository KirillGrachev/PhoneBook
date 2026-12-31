import { useMemo } from 'react';
import { useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';

import { isTauri } from '@/api/backend';
import type { AnnotationChangeDto, ContactAnnotationDto, VisibleFavoritesDto } from '@/api/contracts';
import { annotationApi } from '@/api/directory';
import {
  currentDirectorySnapshot,
  guardDirectoryResult,
  useDirectoryVisibility,
  type VisibilitySnapshot,
} from '@/api/directoryVisibility';
import { CONTACT_FIELDS, readContactOverride } from '@/lib/contactOverrides';
import { useAppStore } from '@/store/useAppStore';

const EMPTY_IDS: string[] = [];
const EMPTY_FIELDS: ContactAnnotationDto['fields'] = {};
const annotationKey = (id: string, snapshot: VisibilitySnapshot) =>
  ['contact-annotation', id, snapshot.generation] as const;
const favoritesKey = (snapshot: VisibilitySnapshot) => ['visible-favorites', snapshot.generation] as const;

function requireEpoch(snapshot: VisibilitySnapshot): string {
  if (!isTauri() || !snapshot.available || snapshot.epoch === null || !currentDirectorySnapshot(snapshot)) {
    throw new Error('Directory verification required');
  }
  return snapshot.epoch;
}

export function useVisibleFavorites() {
  const testMode = useAppStore((state) => state.testMode);
  const demoIds = useAppStore((state) => state.savedContactIds);
  const visibility = useDirectoryVisibility(testMode);
  const native = isTauri() && !testMode;
  const query = useQuery({
    queryKey: favoritesKey(visibility),
    queryFn: () => guardDirectoryResult(() => annotationApi.favorites(requireEpoch(visibility)), visibility),
    enabled: native && visibility.available,
    staleTime: 30_000,
    retry: false,
  });
  const result = native && visibility.available && !query.isError ? query.data : undefined;
  return {
    ids: testMode ? demoIds : (result?.ids ?? EMPTY_IDS),
    legacyRetained: result?.legacyRetained ?? false,
    unavailable: native && (query.isError || !visibility.available),
    pending: native && query.isPending,
    refetch: query.refetch,
  };
}

export function useContactAnnotation(id: string) {
  const testMode = useAppStore((state) => state.testMode);
  const demoFields = useAppStore((state) => state.emailOverrides);
  const demoIds = useAppStore((state) => state.savedContactIds);
  const visibility = useDirectoryVisibility(testMode);
  const native = isTauri() && !testMode;
  const query = useQuery({
    queryKey: annotationKey(id, visibility),
    queryFn: () => guardDirectoryResult(() => annotationApi.contact(id, requireEpoch(visibility)), visibility),
    enabled: native && visibility.available && Boolean(id),
    staleTime: 30_000,
    retry: false,
  });
  const synthetic = useMemo((): ContactAnnotationDto => {
    const fields: ContactAnnotationDto['fields'] = {};
    if (testMode) {
      for (const field of CONTACT_FIELDS) {
        const value = readContactOverride(demoFields, id, field);
        if (value) fields[field] = value;
      }
    }
    return { favorite: testMode && demoIds.includes(id), fields };
  }, [demoFields, demoIds, id, testMode]);
  const result = native && visibility.available && !query.isError ? query.data : undefined;
  return {
    fields: testMode ? synthetic.fields : (result?.fields ?? EMPTY_FIELDS),
    favorite: testMode ? synthetic.favorite : (result?.favorite ?? false),
    canEdit: testMode || Boolean(result),
    unavailable: native && (query.isError || !visibility.available),
    pending: native && query.isPending,
    refetch: query.refetch,
  };
}

// A small, bounded renderer queue avoids out-of-order same-owner replies.
// Exact native epoch checks still protect against changes after IPC dispatch.
let mutationQueue: Promise<void> = Promise.resolve();
let queued = 0;
const MAX_PENDING = 32;

export function mutateOwnedAnnotation(
  client: QueryClient,
  id: string,
  change: AnnotationChangeDto,
  snapshot: VisibilitySnapshot,
): Promise<ContactAnnotationDto> {
  if (queued >= MAX_PENDING) return Promise.reject(new Error('Too many annotation changes'));
  queued++;
  const task = mutationQueue.then(async () => {
    const epoch = requireEpoch(snapshot);
    const entry = annotationKey(id, snapshot);
    const favorites = favoritesKey(snapshot);
    await Promise.all([
      client.cancelQueries({ queryKey: entry, exact: true }),
      client.cancelQueries({ queryKey: favorites, exact: true }),
    ]);
    try {
      const result = await guardDirectoryResult(() => annotationApi.set(id, epoch, change), snapshot);
      if (!currentDirectorySnapshot(snapshot)) throw new Error('Directory verification required');
      client.setQueryData(entry, result);
      if (change.kind === 'favorite') {
        client.setQueryData<VisibleFavoritesDto>(favorites, (old) => {
          if (!old) return old;
          const ids = new Set(old.ids);
          if (result.favorite) ids.add(id);
          else ids.delete(id);
          return { ...old, ids: [...ids].sort() };
        });
      }
      return result;
    } finally {
      // A disk flush error can be ambiguous. Re-read the authoritative state
      // but never put a retired generation back into the query cache.
      if (currentDirectorySnapshot(snapshot)) {
        void client.invalidateQueries({ queryKey: entry, exact: true });
        void client.invalidateQueries({ queryKey: favorites, exact: true });
      }
    }
  });
  mutationQueue = task.then(
    () => undefined,
    () => undefined,
  );
  return task.finally(() => {
    queued--;
  });
}

export function useAnnotationActions() {
  const client = useQueryClient();
  return (id: string, change: AnnotationChangeDto, snapshot: VisibilitySnapshot) =>
    mutateOwnedAnnotation(client, id, change, snapshot);
}
