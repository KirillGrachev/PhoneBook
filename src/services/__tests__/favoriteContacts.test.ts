import { describe, expect, it, vi } from 'vitest';
import type { ContactsService } from '@/services/ContactsService';
import { loadFavoriteSet, normalizeSavedIds, MAX_SAVED_SELECTION_BYTES } from '@/services/favoriteContacts';

function mockService(search: ContactsService['search']): ContactsService {
  return { search, getById: vi.fn(), getPhoto: vi.fn(), listOrganizations: vi.fn(), count: vi.fn() };
}

const contact = { id: 'one', fullName: 'Demo Name' };

describe('loadFavoriteSet', () => {
  it('uses the exact encoded byte budget, including JSON escaping', () => {
    const exact = 'x'.repeat(MAX_SAVED_SELECTION_BYTES - 4);
    expect(normalizeSavedIds([exact, exact])).toEqual([exact]);
    expect(() => normalizeSavedIds(['\u0000'.repeat(MAX_SAVED_SELECTION_BYTES / 5)])).toThrow();
    expect(() => normalizeSavedIds(['\u0410'.repeat(MAX_SAVED_SELECTION_BYTES / 2)])).toThrow();
  });
  it('rejects inconsistent totals or duplicate/unrequested rows rather than returning an incomplete set', async () => {
    const search = vi.fn<ContactsService['search']>();
    search.mockResolvedValueOnce({ contacts: [contact, contact], total: 2 });
    await expect(loadFavoriteSet(mockService(search), ['one', 'two'], false)).rejects.toMatchObject({
      code: 'FAVORITES_CHANGED',
    });
    search.mockReset().mockResolvedValueOnce({ contacts: [contact], total: 2 });
    await expect(loadFavoriteSet(mockService(search), ['one', 'two'], false)).rejects.toMatchObject({
      code: 'FAVORITES_CHANGED',
    });
    const rows = Array.from({ length: 1001 }, (_, index) => ({ id: `row-${index}`, fullName: 'Demo Name' }));
    search
      .mockReset()
      .mockResolvedValueOnce({ contacts: rows.slice(0, 1000), total: 1001 })
      .mockResolvedValueOnce({ contacts: [], total: 1000 });
    await expect(
      loadFavoriteSet(
        mockService(search),
        rows.map((row) => row.id),
        false,
      ),
    ).rejects.toMatchObject({ code: 'FAVORITES_CHANGED' });
    expect(search).toHaveBeenCalledTimes(2);
    search.mockReset().mockResolvedValueOnce({ contacts: [{ id: 'other', fullName: 'Other' }], total: 1 });
    await expect(loadFavoriteSet(mockService(search), ['one'], false)).rejects.toMatchObject({
      code: 'FAVORITES_CHANGED',
    });
  });

  it('rejects a same-size directory mutation between pages', async () => {
    const rows = Array.from({ length: 1001 }, (_, index) => ({ id: `row-${index}`, fullName: 'Demo Name' }));
    const search = vi
      .fn<ContactsService['search']>()
      .mockResolvedValueOnce({ contacts: rows.slice(0, 1000), total: 1001, directoryGeneration: '10' })
      .mockResolvedValueOnce({ contacts: rows.slice(1000), total: 1001, directoryGeneration: '11' });
    await expect(
      loadFavoriteSet(
        mockService(search),
        rows.map((row) => row.id),
        false,
      ),
    ).rejects.toMatchObject({ code: 'FAVORITES_CHANGED' });
  });

  it('does not request pages for an empty or cancelled set', async () => {
    const search = vi.fn<ContactsService['search']>();
    expect(await loadFavoriteSet(mockService(search), [], false)).toEqual([]);
    const controller = new AbortController();
    controller.abort();
    await expect(loadFavoriteSet(mockService(search), ['one'], false, controller.signal)).rejects.toBeDefined();
    expect(search).not.toHaveBeenCalled();
  });
});
