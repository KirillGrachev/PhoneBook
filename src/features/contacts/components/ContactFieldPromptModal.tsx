import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, motion } from 'motion/react';
import { Edit, MailWarning } from '@/components/icons';
import FocusLock, { AutoFocusInside } from '@/components/ui/FocusLock';
import { useTranslation } from 'react-i18next';

import { Switch } from '@/components/ui/Switch';
import type { ContactField } from '@/lib/contactOverrides';

interface ContactFieldPromptModalProps {
  isOpen: boolean;
  fullName: string;
  field: ContactField;
  /** An already saved override (if any) — the initial value. */
  initialValue?: string;
  /** The value currently supplied by Active Directory, if any. */
  directoryValue?: string;
  allowRemember?: boolean;
  busy?: boolean;
  onCancel: () => void;
  onReset?: () => void;
  onSubmit: (value: string, remember: boolean) => void;
}

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/;
const PHONE_RE = /^[+()\d\s-]{2,}$/;

/**
 * Local field input dialog for contacts with missing AD attributes.
 * The email case keeps the existing "write" flow; other fields are saved locally
 * only, so a sparse directory does not block routine work.
 */
export function ContactFieldPromptModal({
  isOpen,
  fullName,
  field,
  initialValue,
  directoryValue,
  allowRemember = true,
  busy = false,
  onCancel,
  onReset,
  onSubmit,
}: ContactFieldPromptModalProps) {
  const { t } = useTranslation();
  const isEmail = field === 'email';
  const isPhone = field === 'mobilePhone' || field === 'ipPhone' || field === 'fullIpPhone';
  const [value, setValue] = useState(initialValue ?? '');
  const [remember, setRemember] = useState(true);
  const [invalid, setInvalid] = useState(false);
  const lastField = useRef<ContactField | null>(null);
  const edited = useRef(false);
  const fieldLabel = t(field);

  useEffect(() => {
    if (!isOpen) {
      lastField.current = null;
      edited.current = false;
      return;
    }
    if (lastField.current !== field) {
      lastField.current = field;
      edited.current = false;
      setRemember(allowRemember);
      setInvalid(false);
    }
    // Never replace a draft explicitly entered by the user with a late
    // annotation response. An unedited prefill is removed on proof failure.
    if (!edited.current) setValue(allowRemember ? (initialValue ?? '') : '');
    if (!allowRemember) setRemember(false);
  }, [isOpen, initialValue, field, allowRemember]);

  useEffect(() => {
    if (!isOpen) {
      return;
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) {
        onCancel();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, onCancel, busy]);

  const submit = () => {
    if (busy || (!isEmail && !allowRemember)) return;
    const next = value.trim();
    if (!next) {
      setInvalid(true);
      return;
    }
    if (isEmail && !EMAIL_RE.test(next)) {
      setInvalid(true);
      return;
    }
    if (isPhone && !PHONE_RE.test(next)) {
      setInvalid(true);
      return;
    }
    onSubmit(next, allowRemember && (isEmail ? remember : true));
  };

  if (typeof document === 'undefined') {
    return null;
  }

  return createPortal(
    <AnimatePresence>
      {isOpen && (
        <FocusLock returnFocus={{ preventScroll: true }} focusOptions={{ preventScroll: true }}>
          <div
            className="fixed inset-0 top-[32px] z-[100] flex items-center justify-center p-4"
            role="alertdialog"
            aria-modal="true"
          >
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              onClick={busy ? undefined : onCancel}
              className="absolute inset-0 bg-black/40 backdrop-blur-sm"
            />
            <motion.div
              initial={{ opacity: 0, y: 15 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: 15 }}
              transition={{ duration: 0.2, ease: 'easeOut' }}
              className="bg-surface w-full max-w-[420px] rounded-[24px] p-6 shadow-2xl border border-border flex flex-col gap-4 relative z-10"
            >
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-[12px] bg-amber-500/10 flex items-center justify-center text-amber-500 shrink-0">
                  {isEmail ? <MailWarning className="w-5 h-5" aria-hidden /> : <Edit className="w-5 h-5" aria-hidden />}
                </div>
                <div className="min-w-0">
                  <h3 className="text-[18px] font-bold text-foreground leading-tight">
                    {isEmail ? t('emailPrompt.title') : t('contactFieldPrompt.title', { field: fieldLabel })}
                  </h3>
                  <p className="text-[13px] text-muted-foreground truncate">{fullName}</p>
                </div>
              </div>

              <p className="text-[13px] text-muted-foreground leading-relaxed">
                {isEmail ? t('emailPrompt.desc') : t('contactFieldPrompt.desc', { field: fieldLabel })}
              </p>

              <AutoFocusInside>
                <input
                  type={isEmail ? 'email' : isPhone ? 'tel' : 'text'}
                  value={value}
                  disabled={busy}
                  onChange={(event) => {
                    edited.current = true;
                    setValue(event.target.value);
                    setInvalid(false);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault();
                      submit();
                    }
                  }}
                  placeholder={
                    isEmail
                      ? t('emailPrompt.placeholder')
                      : isPhone
                        ? t('contactFieldPrompt.phonePlaceholder')
                        : t('contactFieldPrompt.placeholder')
                  }
                  aria-label={isEmail ? t('emailPrompt.placeholder') : fieldLabel}
                  aria-invalid={invalid}
                  className={`w-full h-[44px] px-4 rounded-[12px] bg-input border text-foreground text-[15px] outline-none transition-all placeholder:text-muted-foreground ${
                    invalid ? 'border-red-500/70' : 'border-border'
                  }`}
                />
              </AutoFocusInside>
              {invalid && (
                <span className="text-[12px] text-red-500 font-medium -mt-2">
                  {isEmail
                    ? t('emailPrompt.invalid')
                    : isPhone
                      ? t('contactFieldPrompt.phoneInvalid')
                      : t('contactFieldPrompt.invalid')}
                </span>
              )}

              {isEmail && allowRemember && (
                <label className="flex items-center justify-between gap-3 cursor-pointer">
                  <span className="text-[14px] font-semibold text-foreground">{t('emailPrompt.remember')}</span>
                  <Switch
                    disabled={busy}
                    checked={remember}
                    onChange={setRemember}
                    ariaLabel={t('emailPrompt.remember')}
                  />
                </label>
              )}

              {initialValue && onReset && allowRemember && (
                <button
                  type="button"
                  onClick={onReset}
                  disabled={busy}
                  className="self-start text-[13px] font-semibold text-primary hover:underline cursor-pointer"
                >
                  {directoryValue
                    ? t('contactFieldPrompt.useDirectory', { value: directoryValue })
                    : t('contactFieldPrompt.clearLocal')}
                </button>
              )}

              <div className="flex justify-end gap-3 pt-1">
                <button
                  type="button"
                  onClick={onCancel}
                  disabled={busy}
                  className="px-5 py-2.5 rounded-[12px] text-[14px] font-bold text-foreground/70 hover:bg-input transition-all border border-border bg-surface cursor-pointer"
                >
                  {t('action.cancelBtn')}
                </button>
                <button
                  type="button"
                  onClick={submit}
                  disabled={busy || (!isEmail && !allowRemember)}
                  aria-busy={busy}
                  className="px-5 py-2.5 rounded-[12px] text-[14px] font-bold text-white bg-primary hover:bg-primary-hover transition-all cursor-pointer"
                >
                  {isEmail ? t('emailPrompt.submit') : t('contactFieldPrompt.submit')}
                </button>
              </div>
            </motion.div>
          </div>
        </FocusLock>
      )}
    </AnimatePresence>,
    document.body,
  );
}
