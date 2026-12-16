import { createContext } from 'react';
import type { LocaleCode } from './index';

/** Shape of the locale context exposed to consumers. */
export interface LocaleContextValue {
  locale: LocaleCode;
  setLocale: (code: LocaleCode) => void;
  availableLocales: LocaleCode[];
  getLocaleLabel: (code: LocaleCode) => string;
  /**
   * The org/entity default locale as the regional chain resolved it
   * (regional slice 4), already narrowed to a supported code — `null`
   * when nothing usable is configured. Purely informational: the
   * negotiation already folds it in below the stored user choice.
   */
  orgDefaultLocale: LocaleCode | null;
  /**
   * Feed the org/entity default locale (a raw BCP-47 tag from the regional
   * chain, or `null` to clear). Never persists — only an explicit user
   * choice via `setLocale` does. Unsupported tags are ignored.
   */
  setOrgDefaultLocale: (raw: string | null) => void;
}

/** React context that carries the current locale and setter. */
export const LocaleContext = createContext<LocaleContextValue>({
  locale: 'id',
  setLocale: () => {},
  availableLocales: ['id'],
  getLocaleLabel: () => '',
  orgDefaultLocale: null,
  setOrgDefaultLocale: () => {},
});
