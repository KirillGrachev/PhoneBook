import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { DetailRow } from '@/components/DetailRow';
import { Phone } from '@/components/icons';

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
    expect(screen.getByText('empty')).toBeTruthy();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('marks a locally filled value', () => {
    render(<DetailRow icon={Phone} label="Mobile" value="+7 900 000-00-00" isLocal />);
    expect(screen.getByText('localValue')).toBeTruthy();
  });
});
