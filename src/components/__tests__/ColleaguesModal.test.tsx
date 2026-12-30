import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ColleaguesModal } from '@/components/ColleaguesModal';
import type { ContactsPage } from '@/services/ContactsService';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'ru' } }),
}));

const searchMock = vi.fn();

// Replace the service entirely: the modal fetches results only through it.
vi.mock('@/services/ContactsService', () => ({
  getContactsService: () => ({ search: (...args: unknown[]) => searchMock(...args) }),
}));

// Config persistence is not needed in tests: we check the modal, not the bridge to Rust.
vi.mock('@/store/configStorage', () => ({
  configStorage: {
    getItem: async () => null,
    setItem: async () => {},
    removeItem: async () => {},
  },
  flushConfigSave: vi.fn(),
}));

const COLLEAGUES: ContactsPage = {
  total: 3,
  contacts: [
    { id: 'guid-1', fullName: 'Орлова Ольга Павловна', jobTitle: 'Бухгалтер', department: 'Бухгалтерия' },
    { id: 'guid-2', fullName: 'Петров Пётр Петрович', jobTitle: 'Главный бухгалтер', department: 'Бухгалтерия' },
    { id: 'guid-3', fullName: 'Сидорова Мария Алексеевна', jobTitle: 'Бухгалтер', department: 'Бухгалтерия' },
  ],
};

function renderModal() {
  const client = new QueryClient();
  return render(
    <QueryClientProvider client={client}>
      <ColleaguesModal
        isOpen
        onClose={vi.fn()}
        mode="department"
        value="Бухгалтерия"
        organization="ООО «КМАруда»"
        onSelectContact={vi.fn()}
      />
    </QueryClientProvider>,
  );
}

describe('ColleaguesModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    searchMock.mockResolvedValue(COLLEAGUES);
  });

  it('загруженный список сменяет индикатор загрузки, а не подменяет его мгновенно', async () => {
    renderModal();

    // While the request is in flight — an indicator; after the answer the rows arrive.
    expect(screen.getByText('loading')).toBeTruthy();
    expect(await screen.findByText('Орлова Ольга Павловна')).toBeTruthy();
    expect(screen.queryByText('loading')).toBeNull();
  });

  it('поиск внутри списка фильтрует строки без повторного запроса', async () => {
    const user = userEvent.setup();
    renderModal();
    await screen.findByText('Орлова Ольга Павловна');

    await user.type(screen.getByRole('textbox', { name: 'searchByDepartment' }), 'главный');

    expect(await screen.findByText('Петров Пётр Петрович')).toBeTruthy();
    expect(screen.queryByText('Орлова Ольга Павловна')).toBeNull();
    expect(searchMock).toHaveBeenCalledTimes(1);
  });

  it('пустая выдача показывает пустое состояние вместо списка', async () => {
    searchMock.mockResolvedValue({ contacts: [], total: 0 });
    renderModal();

    expect(await screen.findByText('noResultsInDept')).toBeTruthy();
    expect(screen.queryByText('loading')).toBeNull();
  });
});

describe('colleague query cancellation', () => {
  it('aborts only its own observer when the modal closes', async () => {
    let resolve!: (page: ContactsPage) => void;
    const pending = new Promise<ContactsPage>((yes) => {
      resolve = yes;
    });
    searchMock.mockReset().mockReturnValueOnce(pending);
    const view = renderModal();
    await waitFor(() => expect(searchMock).toHaveBeenCalledTimes(1));
    const signal = searchMock.mock.calls[0][0].signal as AbortSignal;
    expect(signal.aborted).toBe(false);
    view.unmount();
    expect(signal.aborted).toBe(true);
    await act(async () => {
      resolve({ contacts: [], total: 0 });
      await pending;
    });
    expect(searchMock).toHaveBeenCalledTimes(1);
  });
});
