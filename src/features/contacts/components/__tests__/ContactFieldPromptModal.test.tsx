import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { ContactFieldPromptModal } from '@/features/contacts/components/ContactFieldPromptModal';

function renderModal(field: 'email' | 'mobilePhone' | 'department', onSubmit = vi.fn()) {
  render(
    <ContactFieldPromptModal isOpen fullName="Ivanov Ivan" field={field} onCancel={vi.fn()} onSubmit={onSubmit} />,
  );
  return onSubmit;
}

describe('ContactFieldPromptModal', () => {
  it('saves a local value for a non-email field', async () => {
    const onSubmit = renderModal('department');
    const input = screen.getByRole('textbox');
    await userEvent.type(input, 'IT');
    await userEvent.click(screen.getByRole('button', { name: 'contactFieldPrompt.submit' }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith('IT', true));
  });

  it('validates an empty value', async () => {
    const onSubmit = renderModal('department');
    await userEvent.click(screen.getByRole('button', { name: 'contactFieldPrompt.submit' }));
    expect(await screen.findByText('contactFieldPrompt.invalid')).toBeTruthy();
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it('keeps the email write flow and its validation', async () => {
    const onSubmit = renderModal('email');
    const input = screen.getByRole('textbox');
    await userEvent.type(input, 'ivanov@kmaruda.ru');
    await userEvent.click(screen.getByRole('button', { name: 'emailPrompt.submit' }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith('ivanov@kmaruda.ru', true));
  });

  it('offers to restore the directory value for a local override', async () => {
    const onReset = vi.fn();
    render(
      <ContactFieldPromptModal
        isOpen
        fullName="Ivanov Ivan"
        field="department"
        initialValue="Local department"
        directoryValue="AD department"
        onCancel={vi.fn()}
        onReset={onReset}
        onSubmit={vi.fn()}
      />,
    );
    await userEvent.click(screen.getByText(/contactFieldPrompt.useDirectory/));
    expect(onReset).toHaveBeenCalledTimes(1);
  });
});

describe('unverified local field storage', () => {
  it('offers email one-time use but no remember option without owner proof', async () => {
    const submit = vi.fn();
    render(
      <ContactFieldPromptModal
        isOpen
        fullName="Synthetic"
        field="email"
        allowRemember={false}
        onCancel={vi.fn()}
        onSubmit={submit}
      />,
    );
    expect(screen.queryByRole('switch')).toBeNull();
    await userEvent.type(screen.getByRole('textbox'), 'synthetic@example.invalid');
    await userEvent.click(screen.getByRole('button', { name: 'emailPrompt.submit' }));
    expect(submit).toHaveBeenCalledWith('synthetic@example.invalid', false);
  });

  it('blocks local-only submit while save is pending', () => {
    render(
      <ContactFieldPromptModal
        isOpen
        fullName="Synthetic"
        field="department"
        busy
        onCancel={vi.fn()}
        onSubmit={vi.fn()}
      />,
    );
    expect(screen.getByRole('button', { name: 'contactFieldPrompt.submit' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'action.cancelBtn' })).toBeDisabled();
  });
});
