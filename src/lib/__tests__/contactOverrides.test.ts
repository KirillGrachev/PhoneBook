import { describe, expect, it } from 'vitest';

import {
  applyContactOverrides,
  contactOverrideKey,
  readContactOverride,
  writeContactOverride,
} from '@/lib/contactOverrides';
import type { Contact } from '@/types';

const CONTACT: Contact = {
  id: 'guid-1',
  fullName: 'Ivanov Ivan Ivanovich',
  organization: 'KMAruda',
  department: undefined,
  jobTitle: undefined,
  office: undefined,
  manager: undefined,
  email: undefined,
  mobilePhone: undefined,
  ipPhone: undefined,
  fullIpPhone: undefined,
  trueconfId: undefined,
};

describe('contactOverrides', () => {
  it('keeps the legacy email key and namespaces other fields', () => {
    expect(contactOverrideKey('guid-1', 'email')).toBe('guid-1');
    expect(contactOverrideKey('guid-1', 'mobilePhone')).toBe('guid-1:field:mobilePhone');
  });

  it('applies local values without mutating the source contact', () => {
    let overrides = writeContactOverride({}, 'guid-1', 'email', 'ivanov@kmaruda.ru');
    overrides = writeContactOverride(overrides, 'guid-1', 'department', 'IT');
    overrides = writeContactOverride(overrides, 'guid-1', 'manager', 'Petrov Petr');

    const effective = applyContactOverrides(CONTACT, overrides);

    expect(effective.email).toBe('ivanov@kmaruda.ru');
    expect(effective.department).toBe('IT');
    expect(effective.manager).toBe('Petrov Petr');
    expect(CONTACT.email).toBeUndefined();
    expect(CONTACT.department).toBeUndefined();
  });

  it('removes an override when the value becomes empty', () => {
    const overrides = writeContactOverride({}, 'guid-1', 'office', '12');
    expect(readContactOverride(overrides, 'guid-1', 'office')).toBe('12');

    const cleared = writeContactOverride(overrides, 'guid-1', 'office', '   ');
    expect(readContactOverride(cleared, 'guid-1', 'office')).toBeUndefined();
  });
});
