import { useEffect, useMemo } from 'react';
import { keepPreviousData, useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { toast } from 'sonner';
import { useTranslation } from 'react-i18next';

import { translateBackendError } from '@/lib/errors';
import { isPhoneQuery } from '@/lib/searchQuery';
import { getContactsService } from '@/services/ContactsService';
import { ContactSearchEngine } from '@/services/ContactSearchEngine';
import { favoriteResultsChanged, loadFavoriteSet, MAX_CACHED_SAVED_CONTACTS } from '@/services/favoriteContacts';
import { useAppStore } from '@/store/useAppStore';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import type { TabType, Contact } from '@/types';

const SEARCH_DEBOUNCE_MS = 250;
const localSearch = new ContactSearchEngine();
/** The result batch size: the list loads while scrolling, not all at once. */
export const CONTACTS_PAGE_SIZE = 300;

/** Return value of the list hook: contacts, totals and state flags. */
export interface ContactsListResult {
  contacts: Contact[];
  /** The exact total number of matches (not limited by the page). */
  total: number;
  isLoading: boolean;
  isFetching: boolean;
  /**
   * A search term is entered but its result is not known yet: the debounce
   * has not fired, the query is in flight, or stale placeholder data is shown.
   * The UI keeps the "Start searching" hint instead of flashing "No matches"
   * before the backend has actually answered.
   */
  isSearchPending: boolean;
  isFetchingNextPage: boolean;
  hasNextPage: boolean;
  fetchNextPage: () => void;
  isError: boolean;
  error: unknown;
  refetch: () => void;
  /** The result ceiling is reached — suggest the user refine the query. */
  limitReached: boolean;
}

/**
 * The contact list of the current tab with server-side search.
 *
 * * the search string is debounced, the request goes to the backend (SQLite FTS);
 * * the result is paginated: the first page is 300 records, the rest are
 * loaded as a list while scrolling (`useInfiniteQuery`); the whole directory is not
 * transferred and parsed;
 * * a query that looks like a phone number searches the whole directory
 * independent of the tab and organization filters: a number does not "belong" to a tab, and
 * switching tabs would only complicate the search;
 * * "My contacts" are fetched by an exact selection of saved ids;
 * * errors are propagated to the UI (state + toast), not swallowed;
 * * `keepPreviousData` removes list flicker while more characters are typed.
 */
export function useContactsList(
  activeTab: TabType,
  search: string,
  selectedOrg: string | null,
  savedContactIds: string[],
  selectedGroupOrgs: string[] | null = null,
): ContactsListResult {
  const { t } = useTranslation();
  const testMode = useAppStore((state) => state.testMode);
  const hideEmptyContacts = useAppStore((state) => state.hideEmptyContacts);
  // The star in "Organization groups" changes the enterprise selection; the query key
  // must change, otherwise React Query returns the old cache until restart.
  const enterpriseGroupId = useAppStore((state) => state.enterpriseGroupId);
  const debouncedSearch = useDebouncedValue(search, SEARCH_DEBOUNCE_MS);

  // Stable key for starred contacts: rerender only when the set actually changes.
  const savedKey = useMemo(
    () => (activeTab === 'local' ? [...new Set(savedContactIds)].sort() : []),
    [activeTab, savedContactIds],
  );

  // The organization union of the selected group is stable between renders.
  const groupKey = useMemo(
    () => (selectedGroupOrgs ? [...selectedGroupOrgs].sort().join('|') : ''),
    [selectedGroupOrgs],
  );

  // A phone number is searched across the whole directory: tabs and organization filters
  // are disabled so the user does not have to guess the tab.
  const phoneSearch = isPhoneQuery(debouncedSearch);
  const effectiveTab: TabType = phoneSearch ? 'global' : activeTab;
  const effectiveOrg = phoneSearch ? null : selectedOrg;
  const effectiveGroupKey = phoneSearch ? '' : groupKey;
  // We do not show the whole directory on entry: a request goes out only when there is a
  // non-empty search or an explicitly selected organization/group. "My contacts"
  // remain a separate exception - there the set is already limited to starred contacts.
  const hasExplicitScope = activeTab === 'local' || Boolean(selectedOrg?.trim()) || Boolean(selectedGroupOrgs?.length);
  const hasQuery = debouncedSearch.trim() !== '' || hasExplicitScope;
  const localFuzzy = effectiveTab === 'local' && debouncedSearch.trim() !== '';
  const fuzzyFavorites = localFuzzy && savedKey.length <= MAX_CACHED_SAVED_CONTACTS;

  // Reuse the bounded favorite set across fuzzy terms. The existing ['contacts']
  // invalidations after sync/import refresh it; inactive ID sets expire immediately.
  const favoriteSet = useQuery({
    enabled: fuzzyFavorites,
    queryKey: ['contacts', 'favorite-set', { ids: savedKey, hideEmptyContacts, testMode }],
    queryFn: ({ signal }) => loadFavoriteSet(getContactsService(), savedKey, hideEmptyContacts, signal),
    staleTime: 30_000,
    gcTime: 0,
  });

  const query = useInfiniteQuery({
    enabled: hasQuery && !fuzzyFavorites,
    queryKey: [
      'contacts',
      'search',
      {
        activeTab: effectiveTab,
        search: debouncedSearch,
        selectedOrg: effectiveOrg,
        groupKey: effectiveGroupKey,
        enterpriseGroupId,
        savedKey,
        testMode,
        hideEmptyContacts,
      },
    ],
    queryFn: async (context) => {
      const cursor = context.pageParam;
      const page = await getContactsService().search({
        activeTab: effectiveTab,
        search: debouncedSearch,
        organization: effectiveOrg,
        organizations: phoneSearch ? null : selectedGroupOrgs,
        savedIds: savedKey,
        limit: CONTACTS_PAGE_SIZE,
        offset: typeof cursor === 'number' ? cursor : cursor.offset,
        signal: localFuzzy && !fuzzyFavorites ? context.signal : undefined,
        hideEmpty: hideEmptyContacts,
      });
      if (typeof cursor !== 'number' && cursor.generation !== page.directoryGeneration) {
        throw favoriteResultsChanged();
      }
      return page;
    },
    initialPageParam: 0 as number | { offset: number; generation: string },
    getNextPageParam: (lastPage, allPages) => {
      const loaded = allPages.reduce((sum, page) => sum + page.contacts.length, 0);
      if (lastPage.contacts.length !== CONTACTS_PAGE_SIZE || loaded >= lastPage.total) return undefined;
      return lastPage.directoryGeneration ? { offset: loaded, generation: lastPage.directoryGeneration } : loaded;
    },
    // Never temporarily display a different saved selection after IDs change.
    placeholderData: effectiveTab === 'local' ? undefined : keepPreviousData,
    staleTime: 30_000,
  });

  const activeQuery = fuzzyFavorites ? favoriteSet : query;
  const { isError, error, isFetching, isLoading } = activeQuery;
  useEffect(() => {
    if (isError) {
      toast.error(translateBackendError(error, t), {
        id: 'contacts-load-error',
        description: t('errorLoadContacts'),
      });
    }
  }, [isError, error, t]);

  // A visible sign of an ongoing search: while the debounced request runs,
  // keep the loading toast at the bottom (the same slot as sync progress).
  useEffect(() => {
    if (isFetching && debouncedSearch.trim() !== '') {
      toast.loading(t('searchInProgress'), { id: 'search-progress-toast', duration: Infinity });
    } else {
      toast.dismiss('search-progress-toast');
    }
  }, [isFetching, debouncedSearch, t]);

  const contacts = useMemo(() => {
    if (!hasQuery) return [];
    if (fuzzyFavorites) return favoriteSet.data?.filter((contact) => localSearch.match(contact, debouncedSearch)) ?? [];
    return query.data?.pages.flatMap((page) => page.contacts) ?? [];
  }, [hasQuery, fuzzyFavorites, favoriteSet.data, debouncedSearch, query.data]);
  // The sidebar virtualizes contact rows. A filtered bounded set is already
  // complete, so fuzzy search does not need another IPC request on scroll.
  const total = fuzzyFavorites ? contacts.length : hasQuery ? (query.data?.pages[0]?.total ?? 0) : 0;

  // The result for the current input is not known yet while the debounce lags
  // behind the raw search string, or the query for it is still loading/fetching
  // (including keepPreviousData placeholders). Only once it settles may the UI
  // claim "no matches".
  const isSearchPending =
    search.trim() !== debouncedSearch.trim() || (hasQuery && (isLoading || activeQuery.isPlaceholderData));

  return {
    contacts,
    total,
    isLoading: hasQuery && isLoading,
    isFetching: hasQuery && isFetching,
    isSearchPending,
    isFetchingNextPage: !fuzzyFavorites && query.isFetchingNextPage,
    hasNextPage: !fuzzyFavorites && (query.hasNextPage ?? false),
    fetchNextPage: () => {
      if (!fuzzyFavorites) void query.fetchNextPage();
    },
    isError,
    error,
    refetch: () => void activeQuery.refetch(),
    limitReached: !fuzzyFavorites && total > contacts.length && !query.hasNextPage,
  };
}
