import { describe, expect, it } from 'vitest';

import { escapeVcard, foldLine, generateVcard, normalizePhone, splitName } from '@/lib/vcard';
import type { Contact } from '@/types';

const contact: Contact = {
  id: 'guid-1',
  fullName: 'Иванов Иван Иванович',
  ipPhone: '1234',
  fullIpPhone: '+7 (495) 123-45-67',
  mobilePhone: '8 (999) 111-22-33',
  organization: 'ООО «КМАруда»',
  department: 'IT-отдел',
  jobTitle: 'Системный администратор',
  email: 'ivanov@kmaruda.ru',
};

describe('vCard export safety', () => {
  it('escapes all line endings and removes non-text control characters', () => {
    expect(escapeVcard('first\r\nsecond\rthird\nfourth\tfifth\u0000\u0085')).toBe(
      'first\\nsecond\\nthird\\nfourth fifth',
    );
  });

  it('never emits directory fallback ids or malformed ids as content lines', () => {
    const sample: Contact = { id: 'sample-1', fullName: 'Example Person', email: 'person@example.test' };
    for (const id of ['dn:OU=Example', 'sample\r\nX-UNEXPECTED:value', 'sample\rX-UNEXPECTED:value']) {
      const result = generateVcard({ ...sample, id });
      expect(result).not.toContain('UID:');
      expect(result).not.toContain('X-UNEXPECTED:');
      expect(result).toContain('EMAIL;TYPE=INTERNET:person@example.test');
    }
    expect(generateVcard({ ...sample, id: 'sample;1,2' })).toContain('UID:sample\\;1\\,2');
    const result = generateVcard({ ...sample, department: 'one\rtwo\r\nthree\nfour\u0000' });
    expect(result).toContain('ORG:;one\\ntwo\\nthree\\nfour');
    expect(result.replace(/\r\n/g, '')).not.toMatch(/[\r\n\u0000]/);
  });
});

describe('vcard (клиентский генератор)', () => {
  it('формирует валидную структуру vCard 3.0', () => {
    const vcard = generateVcard(contact);
    expect(vcard.startsWith('BEGIN:VCARD\r\nVERSION:3.0\r\n')).toBe(true);
    expect(vcard.endsWith('END:VCARD')).toBe(true);
    expect(vcard).toContain('FN:Иванов Иван Иванович');
    expect(vcard).toContain('N:Иванов;Иван;Иванович;;');
    expect(vcard).toContain('ORG:ООО «КМАруда»;IT-отдел');
    expect(vcard).toContain('TEL;TYPE=CELL:+79991112233');
    expect(vcard).toContain('TEL;TYPE=WORK,VOICE:1234');
    // The mobile is the first TEL: phone clients (Samsung) take the first
    // number as primary; without a mobile number the corporate one comes first.
    expect(vcard.indexOf('TEL;TYPE=CELL')).toBeLessThan(vcard.indexOf('TEL;TYPE=WORK'));
    expect(vcard).toContain('EMAIL;TYPE=INTERNET:ivanov@kmaruda.ru');
    expect(vcard).toContain('UID:guid-1');
  });

  it('без мобильного первым TEL идёт корпоративный', () => {
    const vcard = generateVcard({ ...contact, mobilePhone: undefined });
    const tels = vcard.split('\r\n').filter((line: string) => line.startsWith('TEL;'));
    expect(tels[0]).toContain('TEL;TYPE=WORK,VOICE:');
  });

  it('в режиме предприятия корпоративный TEL — внешний номер', () => {
    const vcard = generateVcard(contact, { preferExternalPhone: true });
    expect(vcard).toContain('TEL;TYPE=WORK,VOICE:+74951234567');
    expect(vcard).not.toContain('TEL;TYPE=WORK,VOICE:1234');
  });

  it('в режиме предприятия без внешнего номера корпоративный TEL отсутствует', () => {
    const vcard = generateVcard({ ...contact, fullIpPhone: undefined }, { preferExternalPhone: true });
    expect(vcard).not.toContain('TEL;TYPE=WORK');
    expect(vcard).toContain('TEL;TYPE=CELL:+79991112233');
  });

  it('экранирует спецсимволы', () => {
    expect(escapeVcard('a\\b;c,d')).toBe('a\\\\b\\;c\\,d');
    expect(escapeVcard('line1\nline2')).toBe('line1\\nline2');
  });

  it('складывает длинные строки по границе 74 октетов', () => {
    const long = `NOTE:${'я'.repeat(60)}`;
    const folded = foldLine(long);
    for (const physical of folded.split('\r\n')) {
      expect(new TextEncoder().encode(physical).length).toBeLessThanOrEqual(74);
    }
    expect(folded).toContain('\r\n ');
    expect(folded.replace(/\r\n /g, '')).toBe(long);
  });

  it('нормализует российские номера', () => {
    expect(normalizePhone('8 (999) 111-22-33')).toBe('+79991112233');
    expect(normalizePhone('79991112233')).toBe('+79991112233');
    expect(normalizePhone('+7 999 111 22 33')).toBe('+79991112233');
    expect(normalizePhone('9991112233')).toBe('+79991112233');
    expect(normalizePhone('1234')).toBe('1234');
  });

  it('разбирает ФИО на компоненты', () => {
    expect(splitName('Иванов Иван Иванович')).toEqual(['Иванов', 'Иван', 'Иванович']);
    expect(splitName('Иванов Иван')).toEqual(['Иванов', 'Иван', '']);
    expect(splitName('Псевдоним')).toEqual(['', 'Псевдоним', '']);
  });
});
