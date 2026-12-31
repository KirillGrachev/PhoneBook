/** Byte limit shared with the native config and organization-group import commands. */
export const MAX_EXCHANGE_FILE_BYTES = 10 * 1024 * 1024;

type ExchangeFileErrorKey =
  'settings.exchangeFileTooLarge' | 'settings.exchangeFileReadFailed' | 'settings.exchangeFileInvalidEncoding';

/** A stable, localizable error without file names, contents or read diagnostics. */
export class ExchangeFileError extends Error {
  constructor(readonly translationKey: ExchangeFileErrorKey) {
    super(translationKey);
    this.name = 'ExchangeFileError';
  }
}

/** Check the native Blob byte size before allocating or decoding the selected file. */
export async function readExchangeFile(file: Pick<File, 'size' | 'arrayBuffer'>): Promise<string> {
  if (!Number.isSafeInteger(file.size) || file.size < 0 || file.size > MAX_EXCHANGE_FILE_BYTES) {
    throw new ExchangeFileError('settings.exchangeFileTooLarge');
  }

  let bytes: ArrayBuffer;
  try {
    bytes = await file.arrayBuffer();
  } catch {
    throw new ExchangeFileError('settings.exchangeFileReadFailed');
  }

  // A real File is immutable; retain the limit if another caller supplies a file-like object.
  if (bytes.byteLength > MAX_EXCHANGE_FILE_BYTES) {
    throw new ExchangeFileError('settings.exchangeFileTooLarge');
  }

  try {
    // Invalid UTF-8 would silently substitute characters and could expand the native IPC payload.
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    throw new ExchangeFileError('settings.exchangeFileInvalidEncoding');
  }
}
