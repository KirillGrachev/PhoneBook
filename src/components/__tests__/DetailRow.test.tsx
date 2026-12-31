import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { DetailRow } from '@/components/DetailRow';
import { Phone } from '@/components/icons';

import { changeUiLanguage } from '@/lib/i18n';

beforeEach(async () => {
  await changeUiLanguage('en');
});

describe('DetailRow', () => {
  it('renders a value and exposes the row as a button', async () => {
    const onClick = vi.fn();
    render(<DetailRow icon={Phone} label="Mobile" value="+7 900 000-00-00" onClick={onClick} copyable />);

    expect(screen.getByText('+7 900 000-00-00')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: /Mobile/ }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it('renders the empty placeholder without a clickable row', () => {
    render(<DetailRow icon={Phone} label="Mobile" />);
    expect(screen.getByText('Empty')).toBeTruthy();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('marks a locally filled value', () => {
    render(<DetailRow icon={Phone} label="Mobile" value="+7 900 000-00-00" isLocal />);
    expect(screen.getByText('Local')).toBeTruthy();
  });
});
