import { ApiError } from '@/api/backend';
import type { Contact } from '@/types';
import { ContactSearchEngine } from './ContactSearchEngine';
import type { ContactsPage, ContactsService } from './ContactsService';

// The persisted encrypted configuration has a 1 MiB limit, including IDs.
export const MAX_SAVED_SELECTION_BYTES = 1024 * 1024;
export const MAX_CACHED_SAVED_CONTACTS = 5_000;
const FAVORITES_FETCH_SIZE = 1_000;
const localSearch = new ContactSearchEngine();

export function favoriteResultsChanged(): ApiError {
  return new ApiError({
    code: 'FAVORITES_CHANGED',
    message: 'Saved contact results changed while loading. Retry the search.',
  });
}

export function normalizeSavedIds(ids: readonly string[]): string[] {
  const unique = [...new Set(ids)].sort();
  if (new TextEncoder().encode(JSON.stringify(unique)).byteLength > MAX_SAVED_SELECTION_BYTES) {
    throw new ApiError({
      code: 'FAVORITES_TOO_LARGE',
      message: 'Saved contact identifiers exceed the 1 MiB request limit.',
    });
  }
  return unique;
}

type FavoritePageFetcher = (ids: string[], hideEmpty: boolean, offset: number, limit: number) => Promise<ContactsPage>;

/** Visit exact pages in their stable directory order without retaining rows. */
async function visitFavoriteSet(
  fetchPage: FavoritePageFetcher,
  ids: string[],
  hideEmpty: boolean,
  visit: (contact: Contact) => void,
  signal?: AbortSignal,
): Promise<string | null> {
  if (ids.length === 0) return null;
  const allowed = new Set(ids);
  const seen = new Set<string>();
  let offset = 0;
  let total: number | undefined;
  let generation: string | null = null;
  do {
    signal?.throwIfAborted();
    const page = await fetchPage(ids, hideEmpty, offset, FAVORITES_FETCH_SIZE);
    signal?.throwIfAborted();
    if (total === undefined) {
      total = page.total;
      generation = page.directoryGeneration ?? null;
    } else if (generation !== (page.directoryGeneration ?? null)) {
      throw favoriteResultsChanged();
    }
    if (
      !Number.isSafeInteger(total) ||
      total < 0 ||
      total > ids.length ||
      page.total !== total ||
      page.contacts.length !== Math.min(FAVORITES_FETCH_SIZE, total - offset)
    ) {
      throw favoriteResultsChanged();
    }
    for (const contact of page.contacts) {
      if (!allowed.has(contact.id) || seen.has(contact.id)) throw favoriteResultsChanged();
      seen.add(contact.id);
      visit(contact);
    }
    offset += page.contacts.length;
  } while (offset < total);
  return generation;
}

/** Fetch a bounded set once for local fuzzy search. No independent cache here. */
export async function loadFavoriteSet(
  service: ContactsService,
  savedIds: readonly string[],
  hideEmpty: boolean,
  signal?: AbortSignal,
): Promise<Contact[]> {
  const ids = normalizeSavedIds(savedIds);
  if (ids.length > MAX_CACHED_SAVED_CONTACTS) {
    throw new ApiError({ code: 'INTERNAL', message: 'Large saved sets must use paginated scanning.' });
  }
  const contacts: Contact[] = [];
  await visitFavoriteSet(
    (savedIds, hideEmpty, offset, limit) =>
      service.search({ activeTab: 'local', savedIds, hideEmpty, offset, limit, signal }),
    ids,
    hideEmpty,
    (contact) => contacts.push(contact),
    signal,
  );
  return contacts;
}

/** Preserve local fuzzy matching for large valid sets without retaining all rows. */
export async function searchFavoriteSet(
  fetchPage: FavoritePageFetcher,
  savedIds: readonly string[],
  hideEmpty: boolean,
  text: string,
  offset: number,
  limit: number,
  signal?: AbortSignal,
): Promise<ContactsPage> {
  const contacts: Contact[] = [];
  let total = 0;
  const directoryGeneration = await visitFavoriteSet(
    fetchPage,
    normalizeSavedIds(savedIds),
    hideEmpty,
    (contact) => {
      if (!localSearch.match(contact, text)) return;
      if (total >= offset && contacts.length < limit) contacts.push(contact);
      total += 1;
    },
    signal,
  );
  return { contacts, total, directoryGeneration };
}
