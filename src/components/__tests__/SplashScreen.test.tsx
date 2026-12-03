import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';

import { SplashScreen } from '@/components/SplashScreen';
import i18n from '@/lib/i18n';

describe('SplashScreen', () => {
  afterEach(async () => {
    await i18n.changeLanguage('en');
  });

  it('uses the active interface language for the title and loading label', async () => {
    await i18n.changeLanguage('ru');
    render(<SplashScreen />);

    expect(screen.getByRole('heading', { name: /Телефонный/ })).toBeTruthy();
    expect(screen.getByRole('heading', { name: /Справочник/ })).toBeTruthy();
    expect(screen.getByText('Загрузка...')).toBeTruthy();
  });
});
