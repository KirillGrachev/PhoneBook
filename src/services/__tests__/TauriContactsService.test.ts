import { afterEach, describe, expect, it, vi } from 'vitest';

import { contactsApi } from '@/api/directory';
import { mapEmployeeToContact, TauriContactsService } from '@/services/TauriContactsService';
import type { EmployeeDto } from '@/api/contracts';
import { MAX_SAVED_SELECTION_BYTES } from '@/services/favoriteContacts';

function employee(pager: string | null): EmployeeDto {
  return {
    objectGuid: 'g1',
    sourceOrg: 'КМАруда',
    samAccountName: 'makevnin_va',
    firstName: 'Владимир',
    lastName: 'Макевнин',
    middleName: null,
    displayName: 'Макевнин Владимир',
    title: 'Специалист',
    department: 'IT',
    company: 'КМАруда',
    office: null,
    email: 'makevnin_va@kmaruda.ru',
    ipPhone: '1234',
    phoneExternal: null,
    phoneMobile: null,
    manager: null,
    pager,
    usnChanged: null,
    updatedAt: null,
  };
}

describe('mapEmployeeToContact: TrueConf ID из AD pager', () => {
  it('берёт pager как есть, вместе с доменом TrueConf-сервера', () => {
    const contact = mapEmployeeToContact(employee('makevnin_va@kma-meet.metholding.com'));
    expect(contact.trueconfId).toBe('makevnin_va@kma-meet.metholding.com');
  });

  it('не подменяет pager логином и не обрезает домен', () => {
    const contact = mapEmployeeToContact(employee('makevnin_va@kma-meet.metholding.com'));
    expect(contact.trueconfId).not.toBe('makevnin_va');
    expect(contact.trueconfId).toContain('@kma-meet.metholding.com');
  });

  it('trim-ит пробелы вокруг значения pager', () => {
    const contact = mapEmployeeToContact(employee('  malakhov@kma-meet.metholding.com  '));
    expect(contact.trueconfId).toBe('malakhov@kma-meet.metholding.com');
  });

  it('пустой pager → кнопки TrueConf нет (без фолбэка на логин)', () => {
    expect(mapEmployeeToContact(employee(null)).trueconfId).toBeUndefined();
    expect(mapEmployeeToContact(employee('   ')).trueconfId).toBeUndefined();
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

function syntheticSaved(index: number, name = 'Demo Name'): EmployeeDto {
  return { ...employee(null), objectGuid: `saved-${index.toString().padStart(4, '0')}`, displayName: name };
}

describe('Tauri saved-contact pages', () => {
  it('uses the exact SQL page and count for a large favorite set', async () => {
    const service = new TauriContactsService();
    const ids = Array.from({ length: 1201 }, (_, index) => syntheticSaved(index).objectGuid);
    const search = vi
      .spyOn(contactsApi, 'search')
      .mockResolvedValue({ items: [syntheticSaved(1200)], total: 1201, directoryGeneration: '1' });
    const result = await service.search({
      activeTab: 'local',
      savedIds: [...ids, ids[0]],
      offset: 1200,
      limit: 300,
      hideEmpty: false,
    });
    expect(result.total).toBe(1201);
    expect(result.contacts.map((contact) => contact.id)).toEqual([ids[1200]]);
    expect(search).toHaveBeenCalledExactlyOnceWith({ ids, offset: 1200, limit: 300, hideEmpty: false });
  });

  it('keeps fuzzy matching on contacts beyond the IPC page ceiling', async () => {
    const service = new TauriContactsService();
    const rows = Array.from({ length: 1002 }, (_, index) =>
      syntheticSaved(index, index === 1001 ? 'Needle Person' : 'Demo Name'),
    );
    const ids = rows.map((row) => row.objectGuid);
    const search = vi.spyOn(contactsApi, 'search').mockImplementation(async ({ offset = 0, limit = 1000 }) => ({
      items: rows.slice(offset ?? 0, (offset ?? 0) + (limit ?? 1000)),
      total: rows.length,
      directoryGeneration: '1',
    }));
    const result = await service.search({ activeTab: 'local', savedIds: ids, search: 'needle', limit: 300 });
    expect(result.total).toBe(1);
    expect(result.contacts.map((contact) => contact.id)).toEqual([ids[1001]]);
    expect(search.mock.calls.map(([params]) => params.offset)).toEqual([0, 1000]);
  });

  it('streams valid sets over 5000, preserving matching order and exact page totals', async () => {
    const service = new TauriContactsService();
    const rows = Array.from({ length: 5002 }, (_, index) =>
      syntheticSaved(index, index % 2 === 0 ? 'Needle Person' : 'Other Person'),
    );
    const ids = rows.map((row) => row.objectGuid);
    const search = vi.spyOn(contactsApi, 'search').mockImplementation(async ({ offset = 0, limit = 1000 }) => ({
      items: rows.slice(offset ?? 0, (offset ?? 0) + (limit ?? 1000)),
      total: rows.length,
      directoryGeneration: '1',
    }));
    const encode = vi.spyOn(TextEncoder.prototype, 'encode');
    const result = await service.search({
      activeTab: 'local',
      savedIds: ids,
      search: 'needle',
      offset: 2499,
      limit: 300,
    });
    expect(result.total).toBe(2501);
    expect(result.contacts.map((contact) => contact.id)).toEqual([ids[4998], ids[5000]]);
    expect(search.mock.calls.map(([params]) => params.offset)).toEqual([0, 1000, 2000, 3000, 4000, 5000]);
    expect(encode.mock.calls.filter(([value]) => value === JSON.stringify(ids))).toHaveLength(1);
    search.mockClear();
    const browse = await service.search({ activeTab: 'local', savedIds: ids, offset: 5000, limit: 300 });
    expect(browse.total).toBe(5002);
    expect(browse.contacts.map((contact) => contact.id)).toEqual([ids[5000], ids[5001]]);
    expect(search).toHaveBeenCalledTimes(1);
  });

  it('rejects oversized UTF-8 encoded ID sets and leaves empty sets empty', async () => {
    const service = new TauriContactsService();
    const search = vi.spyOn(contactsApi, 'search');
    expect(await service.search({ activeTab: 'local', savedIds: [] })).toEqual({ contacts: [], total: 0 });
    const savedIds = ['\u0410'.repeat(MAX_SAVED_SELECTION_BYTES / 2)];
    await expect(service.search({ activeTab: 'local', savedIds })).rejects.toMatchObject({
      code: 'FAVORITES_TOO_LARGE',
    });
    expect(search).not.toHaveBeenCalled();
  });
});

function deferredPage() {
  let resolve!: (page: { items: EmployeeDto[]; total: number }) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<{ items: EmployeeDto[]; total: number }>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

describe('Tauri independent search calls', () => {
  it('preserves their own results across out-of-order scopes and service recreation', async () => {
    const earlier = deferredPage();
    const later = deferredPage();
    const search = vi
      .spyOn(contactsApi, 'search')
      .mockReturnValueOnce(earlier.promise)
      .mockReturnValueOnce(later.promise);
    const first = new TauriContactsService().search({ activeTab: 'global', search: 'Alpha' });
    const second = new TauriContactsService().search({
      activeTab: 'global',
      organization: 'Demo Beta',
      department: 'Research',
    });
    later.resolve({ items: [syntheticSaved(2)], total: 1 });
    expect((await second).contacts[0].id).toBe(syntheticSaved(2).objectGuid);
    earlier.resolve({ items: [syntheticSaved(1)], total: 1 });
    expect((await first).contacts[0].id).toBe(syntheticSaved(1).objectGuid);
    expect(search.mock.calls.every(([params]) => params.requestId === undefined)).toBe(true);
  });

  it('does not dispatch an aborted call or map a canceled native reply', async () => {
    const controller = new AbortController();
    const service = new TauriContactsService();
    const late = deferredPage();
    const search = vi.spyOn(contactsApi, 'search').mockReturnValue(late.promise);
    const pending = service.search({ activeTab: 'global', search: 'Alpha', signal: controller.signal });
    const observed = expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    controller.abort();
    const row = syntheticSaved(1);
    const readName = vi.fn(() => 'Synthetic name');
    Object.defineProperty(row, 'displayName', { get: readName });
    late.resolve({ items: [row], total: 1 });
    await observed;
    expect(readName).not.toHaveBeenCalled();
    await expect(service.search({ activeTab: 'global', signal: controller.signal })).rejects.toMatchObject({
      name: 'AbortError',
    });
    expect(search).toHaveBeenCalledTimes(1);
  });

  it('keeps real failures but reports abort rather than a late native failure for a canceled caller', async () => {
    const controller = new AbortController();
    const late = deferredPage();
    const service = new TauriContactsService();
    const failure = new Error('Synthetic native failure');
    vi.spyOn(contactsApi, 'search').mockReturnValueOnce(late.promise).mockRejectedValueOnce(failure);
    const pending = service.search({ activeTab: 'global', signal: controller.signal });
    const observed = expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    controller.abort();
    late.reject(failure);
    await observed;
    await expect(service.search({ activeTab: 'global' })).rejects.toBe(failure);
  });
});
