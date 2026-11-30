/**
 * Locally filled contact fields.
 *
 * AD does not always contain every attribute. The email prompt already let the
 * user supply a missing address; the same mechanism is available for the other
 * card fields. Values live in the persisted `emailOverrides` map so they
 * survive a restart and follow the normal config export/import flow.
 */
import type { Contact } from '@/types';

export type ContactField =
  | 'email'
  | 'mobilePhone'
  | 'ipPhone'
  | 'fullIpPhone'
  | 'organization'
  | 'department'
  | 'jobTitle'
  | 'office'
  | 'manager';

export const CONTACT_FIELDS: ContactField[] = [
  'email',
  'mobilePhone',
  'ipPhone',
  'fullIpPhone',
  'organization',
  'department',
  'jobTitle',
  'office',
  'manager',
];

/** The original email overrides use the contact id as the key; other fields are namespaced. */
export function contactOverrideKey(contactId: string, field: ContactField): string {
  return field === 'email' ? contactId : `${contactId}:field:${field}`;
}

export function readContactOverride(
  overrides: Record<string, string>,
  contactId: string,
  field: ContactField,
): string | undefined {
  return overrides[contactOverrideKey(contactId, field)];
}

/** Apply every stored override to a contact for display and actions. */
export function applyContactOverrides(contact: Contact, overrides: Record<string, string>): Contact {
  const effective = { ...contact };
  for (const field of CONTACT_FIELDS) {
    const value = readContactOverride(overrides, contact.id, field);
    if (value) {
      effective[field] = value;
    }
  }
  return effective;
}

export function writeContactOverride(
  overrides: Record<string, string>,
  contactId: string,
  field: ContactField,
  value: string,
): Record<string, string> {
  const next = { ...overrides };
  const key = contactOverrideKey(contactId, field);
  const trimmed = value.trim();
  if (trimmed) {
    next[key] = trimmed;
  } else {
    delete next[key];
  }
  return next;
}
