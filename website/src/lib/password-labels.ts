/**
 * i18n keys the password field/meter read, split from the components so an
 * island that only spreads them into its label list (AccountView, whose
 * password section is deferred) does not statically import the password-ui
 * chunk into its initial closure. PasswordField/PasswordStrength re-export
 * these for existing callers/tests.
 */
export const PASSWORD_FIELD_LABELS = [
  'password.confirmLabel',
  'password.confirmPlaceholder',
  'password.hide',
  'password.matchStatusLabel',
  'password.mismatch',
  'password.show',
] as const;

export const PASSWORD_STRENGTH_LABELS = [
  'password.hint',
  'password.meterLabel',
  'password.minLength',
  'password.strengthGood',
  'password.strengthStrong',
  'password.strengthTooShort',
  'password.strengthWeak',
] as const;
