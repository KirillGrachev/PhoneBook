import { render, screen, fireEvent } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { SettingsInterfaceView } from './SettingsInterfaceView';
import { LANGUAGES } from '@/lib/languages';

const setLanguage = vi.fn();
vi.mock('@/store/useAppStore', () => ({
  useAppStore: (select: (state: Record<string, unknown>) => unknown) =>
    select({
      language: 'en',
      setLanguage,
      theme: 'dark',
      setTheme: vi.fn(),
      globalMode: false,
      setGlobalMode: vi.fn(),
      hideEmptyContacts: false,
      setHideEmptyContacts: vi.fn(),
      animationsEnabled: false,
      setAnimationsEnabled: vi.fn(),
      showAvatars: false,
      setShowAvatars: vi.fn(),
    }),
}));
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en' } }),
  initReactI18next: { type: '3rdParty', init: () => undefined },
}));

describe('35-language picker', () => {
  it('exposes all native language names and sends the selected canonical code', () => {
    render(<SettingsInterfaceView />);
    const picker = screen.getByRole('combobox', { name: 'language' });
    expect(screen.getAllByRole('option')).toHaveLength(35);
    for (const { code, nativeName } of LANGUAGES) {
      expect(screen.getByRole('option', { name: nativeName }).getAttribute('value')).toBe(code);
    }
    fireEvent.change(picker, { target: { value: 'kk' } });
    expect(setLanguage).toHaveBeenCalledWith('kk');
  });
});
