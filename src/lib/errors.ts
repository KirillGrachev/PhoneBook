import type { TFunction } from 'i18next';

import { ApiError } from '@/api/backend';

/** Stable IPC error codes only: never substitute untrusted technical details into UI messages. */
export function translateBackendError(error: unknown, t: TFunction): string {
  const { code } = ApiError.from(error);
  return /^[A-Z][A-Z_]*$/.test(code) ? t([`errors.${code}`, 'errors.UNKNOWN']) : t('errors.UNKNOWN');
}
