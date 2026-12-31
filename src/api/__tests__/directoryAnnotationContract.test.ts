import { afterEach, describe, expect, it, vi } from 'vitest';

const { invokeCommand } = vi.hoisted(() => ({ invokeCommand: vi.fn() }));
vi.mock('@/api/backend', () => ({ invokeCommand, isTauri: () => false }));
import { annotationApi, systemApi } from '@/api/directory';

afterEach(() => invokeCommand.mockReset());

describe('native annotation IPC contract', () => {
  it('passes only the public epoch, exact contact ID and typed change', async () => {
    invokeCommand.mockResolvedValue({ favorite: true, fields: {} });
    await annotationApi.set('synthetic', '9007199254740993', { kind: 'favorite', value: true });
    expect(invokeCommand).toHaveBeenCalledWith('set_contact_annotation', {
      id: 'synthetic',
      visibilityEpoch: '9007199254740993',
      change: { kind: 'favorite', value: true },
    });
    invokeCommand.mockClear();
    await annotationApi.contact('synthetic', '9007199254740993');
    expect(invokeCommand).toHaveBeenCalledWith('get_contact_annotation', {
      id: 'synthetic',
      visibilityEpoch: '9007199254740993',
    });
    invokeCommand.mockClear();
    await annotationApi.favorites('9007199254740993');
    expect(invokeCommand).toHaveBeenCalledWith('get_visible_favorites', { visibilityEpoch: '9007199254740993' });
  });

  it('uses the epoch-bound contact action and leaves generic links on the original command', async () => {
    invokeCommand.mockResolvedValue(undefined);
    await systemApi.openContactExternal('mailto:synthetic@example.invalid', '44');
    expect(invokeCommand).toHaveBeenCalledWith('open_contact_external', {
      url: 'mailto:synthetic@example.invalid',
      visibilityEpoch: '44',
    });
    invokeCommand.mockClear();
    await systemApi.openExternal('https://example.invalid');
    expect(invokeCommand).toHaveBeenCalledWith('open_external', { url: 'https://example.invalid' });
  });
});
