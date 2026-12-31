import { lazy, Suspense, useMemo, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { ChevronLeft, Loader2, QrCode } from '@/components/icons';
import { useTranslation } from 'react-i18next';
import { toast } from 'sonner';

import { systemApi } from '@/api/directory';
import { isTauri } from '@/api/backend';
import { translateBackendError } from '@/lib/errors';
import { devLog } from '@/lib/devlog';
import { personNameForLanguage } from '@/lib/transliteration';
import { IconButton } from '@/components/ui/IconButton';
import { ActionConfirmModal } from '@/components/ActionConfirmModal';
import { CompanyInfoCard } from '@/features/contacts/components/CompanyInfoCard';
import { ContactHeader } from '@/features/contacts/components/ContactHeader';
import { ContactInfoCard } from '@/features/contacts/components/ContactInfoCard';
import { ContactFieldPromptModal } from '@/features/contacts/components/ContactFieldPromptModal';
import { applyOwnedContactFields, CONTACT_FIELDS, contactOverrideKey, type ContactField } from '@/lib/contactOverrides';
import { IpPhoneSection } from '@/features/contacts/components/IpPhoneSection';
import { useContact, useVcard } from '@/features/contacts/hooks/useContactData';
import {
  useAnnotationActions,
  useContactAnnotation,
  useVisibleFavorites,
} from '@/features/contacts/hooks/useAnnotations';
import { useAppStore } from '@/store/useAppStore';
import { currentDirectorySnapshot, useDirectoryVisibility } from '@/api/directoryVisibility';
import type { Contact } from '@/types';

const VsimModal = lazy(() => import('@/components/VsimModal').then((module) => ({ default: module.VsimModal })));
const QRCodeLazy = lazy(() => import('@/components/QRCodeComponent'));

interface ContactDetailsProps {
  contactId: string;
  onBack: () => void;
  onDepartmentClick?: (department: string, org?: string) => void;
  /** Clicking a job title: a list of people with the same title in the same organization. */
  onTitleClick?: (title: string, org?: string) => void;
  /** Clicking an office: a list of people in the same office. */
  onOfficeClick?: (office: string, org?: string) => void;
  /** Clicking a manager: opens the manager card (guid or name search). */
  onManagerClick?: (manager: string, managerId?: string) => void;
}

type PendingAction = { type: 'mailto' | 'trueconf'; url: string; manual?: boolean };

/**
 * A smooth skeleton while the vCard is generated: a light background (the QR card is white),
 * a soft pulse and a spinner — instead of a dark square.
 */
function QrPlaceholder({ size }: { size: number }) {
  return (
    <div
      style={{ width: size, height: size }}
      className="rounded-[12px] bg-slate-100 flex items-center justify-center relative overflow-hidden"
    >
      <div className="absolute inset-0 animate-pulse bg-slate-200/70" />
      <Loader2 className="w-6 h-6 text-slate-400 animate-spin relative" aria-hidden />
    </div>
  );
}

/**
 * Contact card.
 *
 * Data is fetched by a point request `get_contact` (not a search over the whole
 * list, as in the original version). The avatar shows the AD photo when avatars
 * are enabled and a photo is available, otherwise a letter (see `Avatar`).
 * External actions (mailto/trueconf) go through the Rust command `open_external`
 * with a scheme allow-list instead of a direct shell plugin.
 */
export function ContactDetails({
  contactId,
  onBack,
  onDepartmentClick,
  onTitleClick,
  onOfficeClick,
  onManagerClick,
}: ContactDetailsProps) {
  const { t, i18n } = useTranslation();
  const testMode = useAppStore((state) => state.testMode);
  const visibility = useDirectoryVisibility(testMode);
  const mountedVisibility = useRef(visibility).current;
  const animationsEnabled = useAppStore((state) => state.animationsEnabled);

  const { data: contact, isLoading, isError } = useContact(contactId);
  const displayName = contact ? personNameForLanguage(contact.fullName, i18n.language) : '';

  const [isVsimOpen, setIsVsimOpen] = useState(false);
  const [pendingAction, setPendingAction] = useState<PendingAction | null>(null);
  const [promptField, setPromptField] = useState<ContactField | null>(null);

  const annotation = useContactAnnotation(contactId);
  const favorites = useVisibleFavorites();
  const changeAnnotation = useAnnotationActions();
  const setDemoOverride = useAppStore((state) => state.setEmailOverride);
  const clearDemoOverride = useAppStore((state) => state.clearEmailOverride);
  const fieldBusy = useRef(false);
  const [savingField, setSavingField] = useState(false);

  const effectiveContact = useMemo<Contact | null>(
    () => (contact ? applyOwnedContactFields(contact, annotation.fields) : null),
    [contact, annotation.fields],
  );
  const effectiveEmail = effectiveContact?.email;
  const localFields = useMemo(
    () => new Set(CONTACT_FIELDS.filter((field) => Boolean(annotation.fields[field]))),
    [annotation.fields],
  );
  const openPrompt = (field: ContactField) => {
    if (!testMode && !currentDirectorySnapshot(mountedVisibility)) return;
    if (field !== 'email' && !annotation.canEdit) {
      toast.error(t('annotations.unavailable'));
      return;
    }
    setPromptField(field);
  };

  const saveField = async (field: ContactField, value: string | null): Promise<boolean> => {
    if (
      !contact ||
      fieldBusy.current ||
      !annotation.canEdit ||
      (!testMode && !currentDirectorySnapshot(mountedVisibility))
    )
      return false;
    fieldBusy.current = true;
    setSavingField(true);
    try {
      if (testMode) {
        const key = contactOverrideKey(contact.id, field);
        if (value === null) clearDemoOverride(key);
        else setDemoOverride(key, value);
      } else {
        await changeAnnotation(contact.id, { kind: 'field', field, value }, mountedVisibility);
        if (!currentDirectorySnapshot(mountedVisibility)) return false;
      }
      return true;
    } catch {
      if (testMode || currentDirectorySnapshot(mountedVisibility)) toast.error(t('annotations.saveFailed'));
      return false;
    } finally {
      fieldBusy.current = false;
      setSavingField(false);
    }
  };

  const resetField = async (field: ContactField) => {
    if (await saveField(field, null)) setPromptField(null);
  };

  const handleWrite = () => {
    if (!testMode && !currentDirectorySnapshot(mountedVisibility)) return;
    if (effectiveEmail) {
      devLog('write', { hasEmail: true });
      setPendingAction({ type: 'mailto', url: `mailto:${effectiveEmail}` });
    } else {
      // There is no email in AD — we offer to enter it manually, the software stays working.
      devLog('write', { hasEmail: false, prompt: true });
      openPrompt('email');
    }
  };

  const handleFieldSubmit = async (value: string, remember: boolean) => {
    if (!contact || !promptField || (!testMode && !currentDirectorySnapshot(mountedVisibility))) return;
    const field = promptField;
    if (remember && !(await saveField(field, value))) return;
    if (!testMode && !currentDirectorySnapshot(mountedVisibility)) return;
    setPromptField(null);
    devLog('write', { hasEmail: field === 'email', manual: true, remember });
    if (field === 'email') {
      setPendingAction({ type: 'mailto', url: `mailto:${value}`, manual: !remember });
    }
  };

  const vcardValue = useVcard(effectiveContact);

  if (isLoading) {
    return (
      <div className="flex-1 flex items-center justify-center text-muted-foreground text-[14px]" role="status">
        {t('loading')}
      </div>
    );
  }

  if (isError || !contact) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center p-6 text-center">
        <p className="text-foreground font-semibold mb-2">{t('failedToLoadContact')}</p>
        <button type="button" onClick={onBack} className="text-primary hover:underline text-[14px] cursor-pointer">
          {t('goBack')}
        </button>
      </div>
    );
  }

  const pendingCurrent =
    pendingAction &&
    (pendingAction.type === 'mailto'
      ? pendingAction.manual || (effectiveEmail && pendingAction.url === `mailto:${effectiveEmail}`)
      : contact.trueconfId && pendingAction.url === `trueconf:${contact.trueconfId}&do=chat`);

  const confirmRunAction = async () => {
    if (pendingAction && pendingCurrent && (testMode || currentDirectorySnapshot(mountedVisibility))) {
      devLog('open-external', { isTrueconf: pendingAction.type === 'trueconf' });
      try {
        if (testMode) await systemApi.openExternal(pendingAction.url);
        else if (mountedVisibility.epoch !== null) {
          await systemApi.openContactExternal(pendingAction.url, mountedVisibility.epoch);
        }
        devLog('open-external', { isTrueconf: pendingAction.type === 'trueconf', ok: true });
      } catch (error) {
        devLog('open-external', { isTrueconf: pendingAction.type === 'trueconf', ok: false });
        // Only a synthetic browser demo can use this fallback. A native
        // rejection may be the expected result of an ownership CAS failure.
        if (testMode && !isTauri() && pendingAction.type === 'mailto') {
          window.location.href = pendingAction.url;
        } else if (testMode || currentDirectorySnapshot(mountedVisibility)) {
          toast.error(translateBackendError(error, t));
        }
      }
    }
    setPendingAction(null);
  };

  return (
    <>
      <AnimatePresence mode="wait">
        <motion.div
          key={contact.id}
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={animationsEnabled ? { duration: 0.15, ease: 'easeInOut' } : { duration: 0 }}
          className="flex-1 w-full relative h-full overflow-y-auto overflow-x-hidden"
        >
          {/* m-auto: on tall screens the card is centered vertically,
              rather than sticking to the top; when space is insufficient - normal scrolling. */}
          <div className="min-h-full flex flex-col pt-20 sm:pt-24 md:pt-10 px-6 xl:px-8 pb-8">
            <div className="m-auto w-full max-w-[1100px]">
              <div className="md:hidden absolute top-4 left-4 z-10 bg-surface rounded-full shadow-sm ring-1 ring-border/50">
                <IconButton onClick={onBack} icon={ChevronLeft} aria-label={t('back')} />
              </div>

              {favorites.legacyRetained && (
                <p role="status" className="mb-3 text-sm text-muted-foreground">
                  {t('annotations.legacyNotice')}
                </p>
              )}
              {annotation.unavailable && (
                <div role="status" className="mb-3 text-sm text-amber-500">
                  {t('annotations.unavailable')}{' '}
                  <button type="button" className="underline" onClick={() => void annotation.refetch()}>
                    {t('annotations.retry')}
                  </button>
                </div>
              )}
              <ContactHeader
                contact={effectiveContact ?? contact}
                onWrite={handleWrite}
                onActionClick={(type, url) => {
                  if (!testMode && !currentDirectorySnapshot(mountedVisibility)) return;
                  devLog('action-request', { isTrueconf: type === 'trueconf' });
                  setPendingAction({ type, url });
                }}
              />

              <IpPhoneSection
                ipPhone={effectiveContact?.ipPhone}
                fullIpPhone={effectiveContact?.fullIpPhone}
                localFields={localFields}
                onPrompt={openPrompt}
              />

              <div className="grid grid-cols-1 lg:grid-cols-2 gap-6 sm:gap-8 lg:gap-5 xl:gap-6 w-full items-start">
                <ContactInfoCard
                  contact={effectiveContact ?? contact}
                  effectiveEmail={effectiveEmail}
                  localFields={localFields}
                  onWrite={handleWrite}
                  onPrompt={openPrompt}
                />
                <CompanyInfoCard
                  contact={effectiveContact ?? contact}
                  localFields={localFields}
                  onDepartmentClick={onDepartmentClick}
                  onTitleClick={onTitleClick}
                  onOfficeClick={onOfficeClick}
                  onManagerClick={onManagerClick}
                  onPrompt={openPrompt}
                />

                <div className="w-full min-w-0 lg:col-span-2">
                  <h3 className="text-[12px] font-bold text-muted-foreground mb-3 px-2 uppercase">{t('scanQrCode')}</h3>
                  <div className="bg-surface rounded-[16px] shadow-sm ring-1 ring-border/50 p-5 sm:p-6 flex flex-col sm:flex-row items-center gap-5 sm:gap-6 transition-colors">
                    <button
                      type="button"
                      onClick={() => {
                        if (testMode || currentDirectorySnapshot(mountedVisibility)) setIsVsimOpen(true);
                      }}
                      className="group relative bg-white p-3.5 rounded-[16px] shadow-sm ring-1 ring-black/5 dark:ring-white/10 dark:shadow-none shrink-0 cursor-pointer outline-none"
                      aria-label={t('scanQrCode')}
                    >
                      <div>
                        <Suspense fallback={<QrPlaceholder size={120} />}>
                          {vcardValue ? (
                            <motion.div
                              initial={{ opacity: 0, scale: 0.96 }}
                              animate={{ opacity: 1, scale: 1 }}
                              transition={animationsEnabled ? { duration: 0.35, ease: 'easeOut' } : { duration: 0 }}
                            >
                              <QRCodeLazy value={vcardValue} size={120} bgColor="#ffffff" fgColor="#000000" level="M" />
                            </motion.div>
                          ) : (
                            <QrPlaceholder size={120} />
                          )}
                        </Suspense>
                      </div>

                      {/* Zoom icon in the center: appears on hover,
                        a dark circle with a white icon - visible on any background */}
                      <span className="absolute inset-0 flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity duration-300 pointer-events-none">
                        <span className="bg-slate-900/90 p-4 rounded-full text-white shadow-xl ring-1 ring-white/30 scale-90 group-hover:scale-100 transition-transform duration-300">
                          <QrCode className="w-7 h-7" aria-hidden />
                        </span>
                      </span>
                    </button>
                    <div className="flex flex-col gap-3 text-center sm:text-left min-w-0">
                      <p className="text-[15px] font-medium text-foreground leading-snug lg:max-w-[400px] break-words">
                        {t('vsimInstruction', { name: displayName })}
                      </p>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <ActionConfirmModal
              isOpen={Boolean(pendingCurrent)}
              type={pendingAction?.type ?? null}
              fullName={displayName}
              email={effectiveEmail}
              onConfirm={() => void confirmRunAction()}
              onCancel={() => setPendingAction(null)}
            />

            <ContactFieldPromptModal
              isOpen={promptField !== null}
              fullName={displayName}
              field={promptField ?? 'email'}
              initialValue={promptField ? annotation.fields[promptField] : undefined}
              allowRemember={annotation.canEdit}
              busy={savingField}
              directoryValue={promptField ? contact[promptField] : undefined}
              onCancel={() => setPromptField(null)}
              onReset={
                promptField
                  ? () => {
                      void resetField(promptField);
                    }
                  : undefined
              }
              onSubmit={(value, remember) => void handleFieldSubmit(value, remember)}
            />
          </div>
        </motion.div>
      </AnimatePresence>
      <Suspense fallback={null}>
        <VsimModal isOpen={isVsimOpen} onClose={() => setIsVsimOpen(false)} contact={effectiveContact} />
      </Suspense>
    </>
  );
}
