import { invokeCommand, isTauri } from '@/api/backend';

type LogFields = Record<string, boolean | number>;

/** Only event-specific flags/counts can enter the local diagnostic log. */
const EVENT_FIELDS = {
  copy: ['length'],
  navigate: ['hasValue'],
  write: ['hasEmail', 'prompt', 'manual', 'remember'],
  'open-external': ['isTrueconf', 'ok'],
  'action-request': ['isTrueconf'],
  favorite: ['saved'],
  trueconf: ['requested'],
  vcard: ['preferExternalPhone', 'hasIpPhone', 'hasExternalPhone', 'mock'],
  sync: ['manual'],
  dedup: ['groups', 'removable', 'removed'],
} as const;

type DevLogScope = keyof typeof EVENT_FIELDS;
const COUNT_FIELDS: ReadonlySet<string> = new Set(['length', 'groups', 'removable', 'removed']);

/**
 * Diagnostics retain operations and counts, never employee names, identifiers,
 * directory attributes, target URLs or free-form backend errors. Desktop
 * events go into the local file log also in release builds.
 */
export function devLog(scope: DevLogScope, details: LogFields): void {
  if (!Object.hasOwn(EVENT_FIELDS, scope)) {
    return;
  }
  const safe: LogFields = {};
  for (const key of EVENT_FIELDS[scope]) {
    const value = details[key];
    if (COUNT_FIELDS.has(key)) {
      if (typeof value === 'number' && Number.isSafeInteger(value) && value >= 0) {
        safe[key] = value;
      }
    } else if (typeof value === 'boolean') {
      safe[key] = value;
    }
  }

  if (import.meta.env.DEV) {
    // eslint-disable-next-line no-console -- centralized dev log
    console.log(`[phonebook:${scope}]`, safe);
  }
  if (isTauri()) {
    void invokeCommand<void>('frontend_log', { level: 'info', scope, message: JSON.stringify(safe) }).catch(() => {});
  }
}

const FRONTEND_EVENTS = {
  'error-boundary': ['render-error'],
  titlebar: ['isMaximized', 'onResized', 'window-action'],
} as const;

/** Keep error event codes, not raw errors/component stacks that may contain personal data. */
export function logFrontend(
  level: 'error' | 'warn' | 'info' | 'debug',
  scope: keyof typeof FRONTEND_EVENTS,
  event: (typeof FRONTEND_EVENTS)[keyof typeof FRONTEND_EVENTS][number],
): void {
  if (!isTauri() || !Object.hasOwn(FRONTEND_EVENTS, scope)) {
    return;
  }
  if (!(FRONTEND_EVENTS[scope] as readonly string[]).includes(event)) {
    return;
  }
  void invokeCommand<void>('frontend_log', { level, scope, message: event }).catch(() => {});
}
