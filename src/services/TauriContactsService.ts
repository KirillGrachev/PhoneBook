import { contactsApi } from '@/api/directory';
import { resolveEnterpriseOrgs } from '@/lib/orgGroups';
import type { EmployeeDto, SearchPageDto, SearchParamsDto } from '@/api/contracts';
import type { Contact } from '@/types';
import { useAppStore } from '@/store/useAppStore';

import { favoriteResultsChanged, normalizeSavedIds, searchFavoriteSet } from './favoriteContacts';
import type { ContactsPage, ContactsQuery, ContactsService } from './ContactsService';

/** Employee (backend DTO) → Contact (UI model). */
export function mapEmployeeToContact(employee: EmployeeDto): Contact {
  const composedName = [employee.lastName, employee.firstName, employee.middleName]
    .filter((part): part is string => Boolean(part && part.trim()))
    .join(' ');

  return {
    id: employee.objectGuid,
    fullName: employee.displayName?.trim() || composedName || employee.samAccountName || '—',
    ipPhone: employee.ipPhone ?? undefined,
    fullIpPhone: employee.phoneExternal ?? undefined,
    mobilePhone: employee.phoneMobile ?? undefined,
    organization: employee.company ?? undefined,
    department: employee.department ?? undefined,
    jobTitle: employee.title ?? undefined,
    email: employee.email ?? undefined,
    // The TrueConf ID lives in the AD pager attribute (see contracts.EmployeeDto) and is
    // used AS IS: the value already contains the TrueConf server domain
    // (`login@kma-meet.metholding.com`) - without the tail the server will not understand
    // which chat to open, and the short name does not carry that domain. pager is empty -
    // there is no "Open in TrueConf" button on the card (see ContactHeader).
    trueconfId: employee.pager?.trim() || undefined,
    office: employee.office ?? undefined,
    manager: employee.manager ?? undefined,
    managerId: employee.managerGuid ?? undefined,
  };
}

/**
 * The production contact source: Rust commands over the SQLite AD cache.
 *
 * The search is server-side (FTS5 + LIKE), so the tab/filter/query string
 * are translated into `search_contacts` parameters, not filtering "everything on the client".
 */
export class TauriContactsService implements ContactsService {
  async search(query: ContactsQuery): Promise<ContactsPage> {
    query.signal?.throwIfAborted();
    if (query.activeTab === 'local') {
      const savedIds = query.savedIds ?? [];
      if (savedIds.length === 0) return { contacts: [], total: 0 };
      const text = query.search?.trim();
      const offset = query.offset ?? 0;
      const hideEmpty = query.hideEmpty ?? true;
      const limit = query.limit && query.limit > 0 ? query.limit : 300;
      if (text) {
        // Normalize the unchanged IDs once per streaming scan, not per page.
        return searchFavoriteSet(
          (ids, hideEmpty, offset, limit) => this.fetchSavedPage(ids, hideEmpty, offset, limit, query.signal),
          savedIds,
          hideEmpty,
          text,
          offset,
          limit,
          query.signal,
        );
      }
      return this.fetchSavedPage(normalizeSavedIds(savedIds), hideEmpty, offset, limit, query.signal);
    }

    const params: SearchParamsDto = {
      limit: query.limit && query.limit > 0 ? query.limit : 300,
      offset: query.offset ?? 0,
      hideEmpty: query.hideEmpty ?? true,
    };

    if (query.activeTab === 'kmaruda') {
      // The enterprise tab works only by the starred group.
      // With no group selected we return empty: we must not substitute the first
      // AD connection or hand out the whole holding source.
      const { ldapConfigs, orgGroups, enterpriseGroupId } = useAppStore.getState();
      const orgs = resolveEnterpriseOrgs(ldapConfigs, orgGroups, enterpriseGroupId);
      if (orgs.length === 0) {
        return { contacts: [], total: 0 };
      }
      params.organizations = orgs;
    } else if (query.organizations?.length) {
      // The organization filter group (global version): the union of organizations.
      params.organizations = query.organizations;
    } else if (query.organization) {
      params.organization = query.organization;
    }

    if (query.department) {
      params.department = query.department;
    }
    if (query.title) {
      params.title = query.title;
    }
    if (query.office) {
      params.office = query.office;
    }
    if (query.search?.trim()) {
      params.query = query.search.trim();
    }

    const page = await this.fetchPage(params, query.signal);
    query.signal?.throwIfAborted();
    return { contacts: page.items.map(mapEmployeeToContact), total: page.total };
  }

  /** Internal exact page; callers have already validated the unchanged ID set. */
  private async fetchSavedPage(
    ids: string[],
    hideEmpty: boolean,
    offset: number,
    limit: number,
    signal?: AbortSignal,
  ): Promise<ContactsPage> {
    const page = await this.fetchPage({ ids, limit, offset, hideEmpty }, signal);
    signal?.throwIfAborted();
    if (!page.directoryGeneration) throw favoriteResultsChanged();
    return {
      contacts: page.items.map(mapEmployeeToContact),
      total: page.total,
      directoryGeneration: page.directoryGeneration,
    };
  }

  /** Tauri invoke cannot abort native SQL; discard canceled replies before mapping. */
  private async fetchPage(params: SearchParamsDto, signal?: AbortSignal): Promise<SearchPageDto> {
    signal?.throwIfAborted();
    try {
      const page = await contactsApi.search(params);
      signal?.throwIfAborted();
      return page;
    } catch (error) {
      signal?.throwIfAborted();
      throw error;
    }
  }

  async getById(id: string): Promise<Contact> {
    return mapEmployeeToContact(await contactsApi.getById(id));
  }

  async getPhoto(id: string): Promise<string | null> {
    return contactsApi.getPhoto(id);
  }

  async listOrganizations(): Promise<string[]> {
    return contactsApi.listOrganizations();
  }

  async count(): Promise<number> {
    return contactsApi.count();
  }
}
