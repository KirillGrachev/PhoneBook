import { describe, expect, it, vi } from 'vitest';

import { MAX_EXCHANGE_FILE_BYTES, readExchangeFile } from '@/lib/exchangeFile';

describe('readExchangeFile', () => {
  it('rejects an oversized file before reading any bytes', async () => {
    const arrayBuffer = vi.fn();
    await expect(readExchangeFile({ size: MAX_EXCHANGE_FILE_BYTES + 1, arrayBuffer })).rejects.toMatchObject({
      translationKey: 'settings.exchangeFileTooLarge',
    });
    expect(arrayBuffer).not.toHaveBeenCalled();
  });

  it('accepts a file at the inclusive byte limit', async () => {
    const bytes = new Uint8Array(MAX_EXCHANGE_FILE_BYTES).fill(0x61);
    const arrayBuffer = vi.fn().mockResolvedValue(bytes.buffer);
    const text = await readExchangeFile({ size: bytes.byteLength, arrayBuffer });

    expect(arrayBuffer).toHaveBeenCalledOnce();
    expect(text.length).toBe(MAX_EXCHANGE_FILE_BYTES);
    expect(text[0]).toBe('a');
    expect(text.at(-1)).toBe('a');
  });

  it('decodes valid UTF-8 and strips an initial BOM', async () => {
    const text = '{"name":"Тест 日本語"}';
    const bytes = new TextEncoder().encode('\uFEFF' + text);
    await expect(readExchangeFile({ size: bytes.byteLength, arrayBuffer: async () => bytes.buffer })).resolves.toBe(
      text,
    );
  });

  it('rejects malformed UTF-8 without displaying file bytes', async () => {
    const bytes = Uint8Array.of(0x61, 0xc3, 0x28);
    await expect(
      readExchangeFile({ size: bytes.byteLength, arrayBuffer: async () => bytes.buffer }),
    ).rejects.toMatchObject({
      message: 'settings.exchangeFileInvalidEncoding',
      translationKey: 'settings.exchangeFileInvalidEncoding',
    });
  });

  it('does not expose read error diagnostics', async () => {
    const arrayBuffer = vi.fn().mockRejectedValue(new Error('synthetic private file path'));
    await expect(readExchangeFile({ size: 2, arrayBuffer })).rejects.toMatchObject({
      message: 'settings.exchangeFileReadFailed',
      translationKey: 'settings.exchangeFileReadFailed',
    });
  });

  it('rejects excessive bytes even if a file-like object misreports its size', async () => {
    const bytes = new ArrayBuffer(MAX_EXCHANGE_FILE_BYTES + 1);
    await expect(readExchangeFile({ size: 1, arrayBuffer: async () => bytes })).rejects.toMatchObject({
      translationKey: 'settings.exchangeFileTooLarge',
    });
  });
});
