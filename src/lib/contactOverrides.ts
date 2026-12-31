/**
 * Locally filled contact fields.
 *
 * AD does not always contain every attribute. The email prompt already let the
 * user supply a missing address; the same mechanism is available for the other
 * card fields. The GUID-only map is now reserved for synthetic demo data;
 * native annotations are supplied only by the owner-bound IPC response.
 */
import type { Contact } from '@/types';

import type { AnnotationFieldDto } from '@/api/contracts';

export type ContactField = AnnotationFieldDto;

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

/** Apply only the current native owner's field-keyed values. */
export function applyOwnedContactFields(contact: Contact, fields: Partial<Record<ContactField, string>>): Contact {
  const effective = { ...contact };
  for (const field of CONTACT_FIELDS) {
    const value = fields[field];
    if (value) {
      effective[field] = value;
      // A manually supplied manager name is not evidence that the old AD GUID
      // identifies that manager. Resolve the new name through current search.
      if (field === 'manager' && value !== contact.manager) effective.managerId = undefined;
    }
  }
  return effective;
}

/** Apply every stored synthetic demo override to a contact. */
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
