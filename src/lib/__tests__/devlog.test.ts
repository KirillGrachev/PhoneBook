import { beforeEach, describe, expect, it, vi } from 'vitest';

import { devLog, logFrontend } from '@/lib/devlog';

const { invokeCommand, isTauri } = vi.hoisted(() => ({ invokeCommand: vi.fn(), isTauri: vi.fn() }));

vi.mock('@/api/backend', () => ({ invokeCommand, isTauri }));

beforeEach(() => {
  invokeCommand.mockReset();
  invokeCommand.mockResolvedValue(undefined);
  isTauri.mockReturnValue(true);
});

describe('private diagnostic logging', () => {
  it('retains only event-specific flags, never contact data or arbitrary numbers', () => {
    const mixed = {
      hasEmail: true,
      prompt: false,
      contactId: 'private-id',
      email: 'person@example.test',
      phone: 12345678,
      url: 'mailto:person@example.test',
    };
    devLog('write', mixed as unknown as Record<string, boolean | number>);
    expect(invokeCommand).toHaveBeenCalledWith('frontend_log', {
      level: 'info',
      scope: 'write',
      message: '{"hasEmail":true,"prompt":false}',
    });
  });

  it('retains duplicate counts but ignores names and non-finite numbers', () => {
    const mixed = { groups: 2, removable: 4, removed: NaN, removableNames: ['Example Person'] };
    devLog('dedup', mixed as unknown as Record<string, boolean | number>);
    expect(invokeCommand).toHaveBeenCalledWith('frontend_log', {
      level: 'info',
      scope: 'dedup',
      message: '{"groups":2,"removable":4}',
    });
  });

  it('rejects numeric values in flag fields and invalid counts', () => {
    devLog('write', { hasEmail: 12345678, prompt: true });
    devLog('dedup', { groups: -2, removable: true, removed: 0.5 });
    expect(invokeCommand).toHaveBeenNthCalledWith(1, 'frontend_log', {
      level: 'info',
      scope: 'write',
      message: '{"prompt":true}',
    });
    expect(invokeCommand).toHaveBeenNthCalledWith(2, 'frontend_log', {
      level: 'info',
      scope: 'dedup',
      message: '{}',
    });
  });

  it('accepts known codes but rejects free-form error messages', () => {
    logFrontend('warn', 'titlebar', 'isMaximized');
    logFrontend('warn', 'titlebar', 'person@example.test' as 'onResized');
    expect(invokeCommand).toHaveBeenCalledTimes(1);
    expect(invokeCommand).toHaveBeenCalledWith('frontend_log', {
      level: 'warn',
      scope: 'titlebar',
      message: 'isMaximized',
    });
  });

  it('does not send diagnostic IPC in browser mode', () => {
    isTauri.mockReturnValue(false);
    devLog('copy', { length: 10 });
    logFrontend('error', 'error-boundary', 'render-error');
    expect(invokeCommand).not.toHaveBeenCalled();
  });
});
