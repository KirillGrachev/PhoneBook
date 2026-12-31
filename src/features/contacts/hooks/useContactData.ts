import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';

import { vcardApi } from '@/api/directory';
import { devLog } from '@/lib/devlog';
import { personNameForLanguage } from '@/lib/transliteration';
import { generateVcard } from '@/lib/vcard';
import { getContactsService, isMockMode } from '@/services/ContactsService';
import { useAppStore } from '@/store/useAppStore';
import { currentDirectorySnapshot, guardDirectoryResult, useDirectoryVisibility } from '@/api/directoryVisibility';
import type { Contact } from '@/types';

/** Contact card: a point selection by id (faster and more precise than searching the list). */
export function useContact(id: string | null) {
  const testMode = useAppStore((state) => state.testMode);
  const visibility = useDirectoryVisibility(testMode);
  return useQuery({
    queryKey: ['contact', id, testMode, visibility.generation],
    queryFn: () =>
      testMode
        ? getContactsService().getById(id as string)
        : guardDirectoryResult(() => getContactsService().getById(id as string), visibility),
    enabled: visibility.available && Boolean(id),
    staleTime: 60_000,
  });
}

/**
 * Avatar photo for the open card, fetched lazily as a `data:` URL.
 * Returns `null` when the contact has no AD photo (letter avatar fallback).
 * Kept out of the search payload so only the visible card loads an image.
 */
export function useContactPhoto(id: string | null) {
  const testMode = useAppStore((state) => state.testMode);
  const visibility = useDirectoryVisibility(testMode);
  const showAvatars = useAppStore((state) => state.showAvatars);
  return useQuery({
    queryKey: ['contact-photo', id, testMode, visibility.generation],
    queryFn: () =>
      testMode
        ? getContactsService().getPhoto(id as string)
        : guardDirectoryResult(() => getContactsService().getPhoto(id as string), visibility),
    // Do not request AD photos while avatars are disabled.
    enabled: visibility.available && Boolean(id) && showAvatars,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

/**
 * vCard for the QR code: in the desktop Rust generates it (a single canonical
 * format); in demo mode — a local generator; if the command fails
 * a local fallback is used.
 */
export function useVcard(contact: Contact | null | undefined): string {
  const { i18n } = useTranslation();
  const [vcard, setVcard] = useState<{
    value: string;
    generation: number;
    source: Contact | null | undefined;
    displayName: string;
    external: boolean;
  }>({ value: '', generation: -1, source: null, displayName: '', external: false });
  const testMode = useAppStore((state) => state.testMode);
  const visibility = useDirectoryVisibility(testMode);
  const displayName = contact ? personNameForLanguage(contact.fullName, i18n.language) : '';
  // The enterprise tab of the non-global version: the QR substitutes the external
  // IP telephony number (the internal one is not dialable from outside). In the global
  // version and on the other tabs - normal behavior.
  const activeTab = useAppStore((state) => state.activeTab);
  const preferExternalPhone = activeTab === 'kmaruda';

  useEffect(() => {
    if (!contact || !visibility.available) {
      setVcard({
        value: '',
        generation: visibility.generation,
        source: contact,
        displayName,
        external: preferExternalPhone,
      });
      return;
    }

    const vcardContact = { ...contact, fullName: displayName };
    const fallback = generateVcard(vcardContact, { preferExternalPhone });
    devLog('vcard', {
      preferExternalPhone,
      hasIpPhone: Boolean(contact.ipPhone),
      hasExternalPhone: Boolean(contact.fullIpPhone),
      mock: isMockMode(),
    });
    if (isMockMode()) {
      setVcard({
        value: fallback,
        generation: visibility.generation,
        source: contact,
        displayName,
        external: preferExternalPhone,
      });
      return;
    }

    let cancelled = false;
    vcardApi
      .generate({
        id: contact.id,
        fullName: displayName,
        organization: contact.organization ?? null,
        department: contact.department ?? null,
        jobTitle: contact.jobTitle ?? null,
        mobilePhone: contact.mobilePhone ?? null,
        ipPhone: contact.ipPhone ?? null,
        phoneExternal: contact.fullIpPhone ?? null,
        preferExternalPhone,
        email: contact.email ?? null,
      })
      .then((value) => {
        if (!cancelled && currentDirectorySnapshot(visibility)) {
          setVcard({
            value,
            generation: visibility.generation,
            source: contact,
            displayName,
            external: preferExternalPhone,
          });
        }
      })
      .catch(() => {
        console.warn('[vcard] backend unavailable, using local generator');
        if (!cancelled && currentDirectorySnapshot(visibility)) {
          setVcard({
            value: fallback,
            generation: visibility.generation,
            source: contact,
            displayName,
            external: preferExternalPhone,
          });
        }
      });

    return () => {
      cancelled = true;
    };
  }, [contact, displayName, preferExternalPhone, visibility]);

  return visibility.available &&
    vcard.generation === visibility.generation &&
    vcard.source === contact &&
    vcard.displayName === displayName &&
    vcard.external === preferExternalPhone
    ? vcard.value
    : '';
}
