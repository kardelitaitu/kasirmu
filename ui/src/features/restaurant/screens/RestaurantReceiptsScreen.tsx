import { useState, useEffect, useCallback, useMemo, useRef, type ChangeEvent, type Dispatch, type ReactNode, type RefObject, type SetStateAction } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components/requiredLocalized';
import { l10nErrorMessage } from '@/utils/app-error';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { UnsavedChangesDialog } from '@/components/UnsavedChangesDialog';
import { useToast } from '@/components/Toast';
import { useOptionalSettings } from '@/contexts/SettingsContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { readScoped, writeScoped } from '@/utils/scopedStorage';
import { thousandsSepFor } from '@/utils/storage';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { useAuth } from '@/contexts/AuthContext';
import { useTerminalHardware } from '@/hooks/useTerminalHardware';
import { FEATURES, useFeatures } from '@/hooks/useFeatures';
import {
  setReceiptSettingsScoped,
  setUserPreferencesScoped,
  getUserPreferencesScoped,
  setSettingScoped,
} from '@/api/settings';
import { getReceiptFormatScoped, setReceiptLayoutScoped } from '@/api/receipt-format';
import { getPrimaryLocationScoped } from '@/api/locations';
import { printSalesReceipt } from '@/api/sales';
import { printKdsChitScoped } from '@/api/kds';
import { openCashDrawerScoped } from '@/api/hardware';
import SettingsSelect from '@/features/settings/SettingsSelect';
import { tierSatisfies } from '@/utils/tierLevel';
import { asArray } from '@/utils/ipc-payload';
import {
  clamp,
  rollWidthMm as paperRollWidth,
  printableAreaMm as areaMm,
  approxCols as colsFor,
  formatPrice as _formatPrice,
  fontSizeClass,
  computeReceiptPreview,
  TEST_PRINT_CODES,
  formatTestPrintResult,
  classifyTestPrintError,
  type ReceiptFontSize,
  type ReceiptLogoPosition,
  type TestPrintCode,
  type TestPrintResult,
  type DecimalSeparator,
} from './receiptLogic';
import './RestaurantSettingsScreens.css';

const FALLBACK_SETTINGS = {
  receipt: {
    showCurrency: false,
    decimalSeparator: 'dot',
    showTax: true,
    footer: '',
    paperWidth: 'standard',
    showTableNumber: false,
    marginTop: 5,
    marginBottom: 8,
    marginLeft: 3,
    marginRight: 3,
    taxRoundingMode: 'half_up',
  },
  store: {
    name: '',
    address: '',
    taxId: '',
    currency: 'IDR',
    branch: '',
    logo: '',
    thousandsSeparator: 'none',
  },
};

export const MAX_HEADER_TITLE_LENGTH = 26;
export const MAX_HEADER_LINE_LENGTH = 49;

export interface RestaurantReceiptsScreenProps {
  terminalId?: string;
  onSaved?: () => void;
  onBack?: (() => void) | undefined;
  tablesEnabled?: boolean;
}

interface ReceiptFormValues {
  paperWidth: 'standard' | 'narrow';
  fontSize: ReceiptFontSize;
  showCurrency: boolean;
  showThousandsSeparator: boolean;
  showDecimals: boolean;
  showTax: boolean;
  showTableNumber: boolean;
  taxRoundingMode: 'half_up' | 'truncate';
  footer: string;
  showReceiptCode: boolean;
  showDateTime: boolean;
  showStaffName: boolean;
  showFooter: boolean;
  showItemNotes: boolean;
  taxRatePercent: number;
  businessLogo: string;
  logoPosition: ReceiptLogoPosition;
  headerTitle: string;
  headerLine1: string;
  headerLine2: string;
  marginTop: number;
  marginBottom: number;
  marginLeft: number;
  marginRight: number;
  printerConnection: 'auto' | 'network' | 'usb' | 'serial' | 'bluetooth' | 'disabled';
  printerDevicePath: string;
  printerPaperSize: '80' | '58';
  kitchenConnection: 'disabled' | 'network' | 'usb' | 'serial' | 'bluetooth' | 'auto';
  kitchenDevicePath: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function normalizeLogoInput(val: string): string {
  const trimmed = val.trim();
  if (trimmed.startsWith('<svg') || (trimmed.startsWith('<?xml') && trimmed.includes('<svg'))) {
    return `data:image/svg+xml;utf8,${encodeURIComponent(trimmed)}`;
  }
  return trimmed;
}

type L10n = ReturnType<typeof useLocalization>['l10n'];

interface ReceiptsView extends ReceiptFormValues {
  setPaperWidth: Dispatch<SetStateAction<ReceiptFormValues['paperWidth']>>;
  setFontSize: Dispatch<SetStateAction<ReceiptFormValues['fontSize']>>;
  setShowCurrency: Dispatch<SetStateAction<ReceiptFormValues['showCurrency']>>;
  setShowThousandsSeparator: Dispatch<SetStateAction<ReceiptFormValues['showThousandsSeparator']>>;
  setShowDecimals: Dispatch<SetStateAction<ReceiptFormValues['showDecimals']>>;
  setShowTableNumber: Dispatch<SetStateAction<ReceiptFormValues['showTableNumber']>>;
  setTaxRoundingMode: Dispatch<SetStateAction<ReceiptFormValues['taxRoundingMode']>>;
  setFooter: Dispatch<SetStateAction<ReceiptFormValues['footer']>>;
  setShowReceiptCode: Dispatch<SetStateAction<ReceiptFormValues['showReceiptCode']>>;
  setShowDateTime: Dispatch<SetStateAction<ReceiptFormValues['showDateTime']>>;
  setShowStaffName: Dispatch<SetStateAction<ReceiptFormValues['showStaffName']>>;
  setShowFooter: Dispatch<SetStateAction<ReceiptFormValues['showFooter']>>;
  setShowItemNotes: Dispatch<SetStateAction<ReceiptFormValues['showItemNotes']>>;
  setShowTax: Dispatch<SetStateAction<ReceiptFormValues['showTax']>>;
  setTaxRatePercent: Dispatch<SetStateAction<ReceiptFormValues['taxRatePercent']>>;
  setBusinessLogo: Dispatch<SetStateAction<ReceiptFormValues['businessLogo']>>;
  setLogoPosition: Dispatch<SetStateAction<ReceiptFormValues['logoPosition']>>;
  setHeaderTitle: Dispatch<SetStateAction<ReceiptFormValues['headerTitle']>>;
  setHeaderLine1: Dispatch<SetStateAction<ReceiptFormValues['headerLine1']>>;
  setHeaderLine2: Dispatch<SetStateAction<ReceiptFormValues['headerLine2']>>;
  setMarginTop: Dispatch<SetStateAction<ReceiptFormValues['marginTop']>>;
  setMarginBottom: Dispatch<SetStateAction<ReceiptFormValues['marginBottom']>>;
  setMarginLeft: Dispatch<SetStateAction<ReceiptFormValues['marginLeft']>>;
  setMarginRight: Dispatch<SetStateAction<ReceiptFormValues['marginRight']>>;
  l10n: L10n;
  onBack?: (() => void) | undefined;
  handleRequestBack: () => void;
  loadFailed: boolean;
  hw: ReturnType<typeof useTerminalHardware>;
  receiptInitializedRef: { current: boolean };
  hwInitializedRef: { current: boolean };
  setReloadNonce: Dispatch<SetStateAction<number>>;
  dirty: boolean;
  saving: boolean;
  handleSave: () => Promise<void>;
  sessionToken: ReturnType<typeof useWorkspace>['sessionToken'];
  previewMode: 'customer' | 'kitchen';
  setPreviewMode: Dispatch<SetStateAction<'customer' | 'kitchen'>>;
  tablesEnabled: boolean;
  staffDisplayName: string;
  isFreeTier: boolean;
  hasKdsFeature: boolean;
  settings: { store: { name: string } };
  formatPrice: (amount: number) => string;
  sampleItem1Price: number;
  sampleItem2Price: number;
  sampleItem3Price: number;
  sampleSubtotal: number;
  sampleTax: number;
  sampleTotal: number;
  sampleCash: number;
  sampleChange: number;
  approxCols: number;
  printableAreaMm: number;
  rollWidthMm: number;
  testingPrint: boolean;
  handleTestPrint: () => Promise<void>;
  testingKitchenChit: boolean;
  handleTestKitchenChit: () => Promise<void>;
  testingDrawer: boolean;
  handleTestDrawer: () => Promise<void>;
  testPrintResult: TestPrintResult | null;
  testPrintMessage: (res: { messageId: string; detail?: string }) => string;
  fileInputRef: RefObject<HTMLInputElement | null>;
  handleLogoFileChange: (e: ChangeEvent<HTMLInputElement>) => void;
  btPermissionsGranted: boolean | null;
  pairedBtDevices: Array<{ name: string; address: string }>;
  refreshBluetoothDevices: () => void;
  handlePrinterConnectionChange: (v: string) => void;
  handlePrinterDevicePathChange: (v: string) => void;
  handlePrinterPaperSizeChange: (v: string) => void;
  handleKitchenConnectionChange: (v: string) => void;
  handleKitchenDevicePathChange: (v: string) => void;
}


// skipcq: JS-0067 -- ES module scope, not the global scope
function requestBluetoothPermissionIfNeeded(): void {
  const win = window as unknown as {
    __kasirmuNative?: {
      hasBluetoothPermissions?: () => boolean;
      requestBluetoothPermissions?: () => void;
    };
  };
  if (win.__kasirmuNative?.hasBluetoothPermissions && !win.__kasirmuNative.hasBluetoothPermissions()) {
    win.__kasirmuNative.requestBluetoothPermissions?.();
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function readBluetoothState(): { granted: boolean; devices: Array<{ name: string; address: string }> | null } | null {
  const win = window as unknown as {
    __kasirmuNative?: {
      hasBluetoothPermissions?: () => boolean;
      getPairedBluetoothDevices?: () => string;
    };
  };
  if (!win.__kasirmuNative?.hasBluetoothPermissions) return null;
  const granted = win.__kasirmuNative.hasBluetoothPermissions();
  if (!granted || !win.__kasirmuNative.getPairedBluetoothDevices) return { granted, devices: null };
  try {
    const list = JSON.parse(win.__kasirmuNative.getPairedBluetoothDevices()) as Array<{ name: string; address: string }>;
    return { granted, devices: asArray<typeof list[number]>(list) };
  } catch {
    return { granted, devices: [] };
  }
}

type PrinterConnectionKind = ReceiptFormValues['printerConnection'];

// skipcq: JS-0067 -- ES module scope, not the global scope
function printerPreflightCode(connection: PrinterConnectionKind, devicePath: string): TestPrintCode | null {
  if (connection === 'disabled') return TEST_PRINT_CODES.ERR_PRINTER_DISABLED;
  if (connection === 'network' && !devicePath.trim()) return TEST_PRINT_CODES.ERR_MISSING_HOST;
  if ((connection === 'usb' || connection === 'serial' || connection === 'bluetooth') && !devicePath.trim()) {
    return TEST_PRINT_CODES.ERR_MISSING_PORT;
  }
  return null;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
async function waitAtLeast500ms(start: number): Promise<void> {
  const elapsed = Date.now() - start;
  if (elapsed < 500) {
    await new Promise((resolve) => setTimeout(resolve, 500 - elapsed));
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function testPrintPayload(input: {
  currency: string;
  showTax: boolean;
  taxRatePercent: number;
  showItemNotes: boolean;
  tablesEnabled: boolean;
  showTableNumber: boolean;
}): Parameters<typeof printSalesReceipt>[1] {
  const { currency, showTax, taxRatePercent, showItemNotes, tablesEnabled, showTableNumber } = input;
  return {
    receiptNumber: '01-01-260929-01-000042',
    date: new Date().toLocaleDateString(),
    subtotal: { minorUnits: 30000, currency },
    ...(showTax ? { tax: { minorUnits: Math.round(30000 * (taxRatePercent / 100)), currency } } : {}),
    total: { minorUnits: showTax ? Math.round(30000 * (1 + taxRatePercent / 100)) : 30000, currency },
    items: [
      {
        name: 'Nasi Goreng Spesial',
        quantity: 1,
        unitPrice: { minorUnits: 25000, currency },
        totalPrice: { minorUnits: 25000, currency },
        ...(showItemNotes ? { note: 'pedas' } : {}),
      },
      {
        name: 'Es Teh Manis',
        quantity: 1,
        unitPrice: { minorUnits: 5000, currency },
        totalPrice: { minorUnits: 5000, currency },
      },
    ],
    payments: [
      {
        method: 'cash',
        amount: { minorUnits: 35000, currency },
        change: null,
      },
    ],
    ...(tablesEnabled && showTableNumber ? { tableNumber: 'Table 1' } : {}),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function cacheReceiptPrefs(values: ReceiptFormValues, resolvedStoreId: string | null): void {
  try {
    writeScoped('resto_rcpt_header_title', resolvedStoreId, values.headerTitle);
    writeScoped('resto_rcpt_header_line1', resolvedStoreId, values.headerLine1);
    writeScoped('resto_rcpt_header_line2', resolvedStoreId, values.headerLine2);
    writeScoped('resto_rcpt_font_size', resolvedStoreId, values.fontSize);
    writeScoped('resto_rcpt_show_code', resolvedStoreId, String(values.showReceiptCode));
    writeScoped('resto_rcpt_show_dt', resolvedStoreId, String(values.showDateTime));
    writeScoped('resto_rcpt_show_staff', resolvedStoreId, String(values.showStaffName));
    writeScoped('resto_rcpt_show_footer', resolvedStoreId, String(values.showFooter));
    writeScoped('resto_rcpt_show_item_notes', resolvedStoreId, String(values.showItemNotes));
    writeScoped('resto_rcpt_thousands_sep', resolvedStoreId, String(values.showThousandsSeparator));
    writeScoped('resto_rcpt_show_decimals', resolvedStoreId, String(values.showDecimals));
    writeScoped('resto_rcpt_tax_rate', resolvedStoreId, String(values.taxRatePercent));
    writeScoped('resto_rcpt_logo', resolvedStoreId, values.businessLogo);
    writeScoped('resto_rcpt_logo_pos', resolvedStoreId, values.logoPosition);
  } catch {
    // Safe to ignore
  }
}


type ReceiptFormSetters = Pick<ReceiptsView,
  'setPaperWidth' | 'setFontSize' | 'setShowCurrency' | 'setShowThousandsSeparator'
  | 'setShowDecimals' | 'setShowTableNumber' | 'setTaxRoundingMode' | 'setFooter'
  | 'setShowReceiptCode' | 'setShowDateTime' | 'setShowStaffName' | 'setShowFooter'
  | 'setShowItemNotes' | 'setShowTax' | 'setTaxRatePercent' | 'setBusinessLogo'
  | 'setLogoPosition' | 'setHeaderTitle' | 'setHeaderLine1' | 'setHeaderLine2'
  | 'setMarginTop' | 'setMarginBottom' | 'setMarginLeft' | 'setMarginRight'>;

interface InitialReceiptSettings {
  receipt: {
    paperWidth: string;
    showCurrency: boolean;
    showTax: boolean;
    showTableNumber: boolean;
    taxRoundingMode?: string | null;
    footer?: string | null;
    marginTop?: number | null;
    marginBottom?: number | null;
    marginLeft?: number | null;
    marginRight?: number | null;
  };
  store: {
    logo?: string | null;
    name: string;
    address?: string | null;
    thousandsSeparator?: string | null;
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyReceiptFormValues(values: ReceiptFormValues, setters: ReceiptFormSetters): void {
  setters.setPaperWidth(values.paperWidth);
  setters.setShowCurrency(values.showCurrency);
  setters.setShowThousandsSeparator(values.showThousandsSeparator);
  setters.setShowDecimals(values.showDecimals);
  setters.setShowTax(values.showTax);
  setters.setShowTableNumber(values.showTableNumber);
  setters.setTaxRoundingMode(values.taxRoundingMode);
  setters.setFooter(values.footer);
  setters.setMarginTop(values.marginTop);
  setters.setMarginBottom(values.marginBottom);
  setters.setMarginLeft(values.marginLeft);
  setters.setMarginRight(values.marginRight);
  setters.setBusinessLogo(values.businessLogo);
  setters.setHeaderTitle(values.headerTitle);
  setters.setHeaderLine1(values.headerLine1);
  setters.setHeaderLine2(values.headerLine2);
  setters.setFontSize(values.fontSize);
  setters.setShowReceiptCode(values.showReceiptCode);
  setters.setShowDateTime(values.showDateTime);
  setters.setShowStaffName(values.showStaffName);
  setters.setShowFooter(values.showFooter);
  setters.setShowItemNotes(values.showItemNotes);
  setters.setTaxRatePercent(values.taxRatePercent);
  setters.setLogoPosition(values.logoPosition);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function overlayLocalHeaderPrefs(values: ReceiptFormValues, resolvedStoreId: string): void {
  const localTitle = readScoped('resto_rcpt_header_title', resolvedStoreId);
  if (localTitle !== null) values.headerTitle = localTitle.slice(0, MAX_HEADER_TITLE_LENGTH);
  const localL1 = readScoped('resto_rcpt_header_line1', resolvedStoreId);
  if (localL1 !== null) values.headerLine1 = localL1.slice(0, MAX_HEADER_LINE_LENGTH);
  const localL2 = readScoped('resto_rcpt_header_line2', resolvedStoreId);
  if (localL2 !== null) values.headerLine2 = localL2.slice(0, MAX_HEADER_LINE_LENGTH);
  const localFontSize = readScoped('resto_rcpt_font_size', resolvedStoreId);
  if (localFontSize && ['very_small', 'small', 'medium', 'large'].includes(localFontSize)) {
    values.fontSize = localFontSize as ReceiptFontSize;
  }
  const localLogo = readScoped('resto_rcpt_logo', resolvedStoreId);
  if (localLogo) values.businessLogo = localLogo;
  const localLogoPos = readScoped('resto_rcpt_logo_pos', resolvedStoreId);
  if (localLogoPos && ['top', 'left', 'right'].includes(localLogoPos)) {
    values.logoPosition = localLogoPos as ReceiptLogoPosition;
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function localBoolPref(key: string, resolvedStoreId: string): boolean | null {
  const raw = readScoped(key, resolvedStoreId);
  return raw === null ? null : raw === 'true';
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function overlayLocalTogglePrefs(
  values: ReceiptFormValues,
  settings: InitialReceiptSettings,
  resolvedStoreId: string,
): void {
  values.showReceiptCode = localBoolPref('resto_rcpt_show_code', resolvedStoreId) ?? values.showReceiptCode;
  values.showDateTime = localBoolPref('resto_rcpt_show_dt', resolvedStoreId) ?? values.showDateTime;
  values.showStaffName = localBoolPref('resto_rcpt_show_staff', resolvedStoreId) ?? values.showStaffName;
  values.showFooter = localBoolPref('resto_rcpt_show_footer', resolvedStoreId) ?? values.showFooter;
  values.showItemNotes = localBoolPref('resto_rcpt_show_item_notes', resolvedStoreId) ?? values.showItemNotes;
  // The STORE setting is authoritative: it is what the printer reads, so a
  // cached browser value must not resurrect a choice another terminal has since
  // changed. The cache still seeds the toggle when the store row carries no
  // value at all (an older bridge, or a store that never set the key).
  const localThousandsSep = readScoped('resto_rcpt_thousands_sep', resolvedStoreId);
  if (localThousandsSep !== null && settings.store.thousandsSeparator == null) {
    values.showThousandsSeparator = localThousandsSep === 'true';
  }
  values.showDecimals = localBoolPref('resto_rcpt_show_decimals', resolvedStoreId) ?? values.showDecimals;
  const localTaxRate = readScoped('resto_rcpt_tax_rate', resolvedStoreId);
  if (localTaxRate !== null && !isNaN(Number(localTaxRate))) {
    values.taxRatePercent = clamp(Number(localTaxRate), 0, 100);
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function receiptBaseValues(settings: InitialReceiptSettings): Omit<ReceiptFormValues,
  'printerConnection' | 'printerDevicePath' | 'printerPaperSize' | 'kitchenConnection' | 'kitchenDevicePath'> {
  return {
    paperWidth: settings.receipt.paperWidth === 'narrow' ? 'narrow' : 'standard',
    fontSize: 'medium',
    showCurrency: settings.receipt.showCurrency,
    // The toggle mirrors the setting the PRINTER reads
    // (`currency.thousands_separator`, hardware.rs:441-460). Initialising it to
    // `false` regardless made the preview disagree with the paper on every store
    // that had configured grouping — and the save below only wrote the
    // localStorage key `resto_rcpt_thousands_sep`, which no Rust code reads
    // (RESTO-RCPT-GROUPING-TOGGLE-INERT-01).
    showThousandsSeparator: thousandsSepFor(settings.store.thousandsSeparator) !== 'none',
    showDecimals: false,
    showTax: settings.receipt.showTax,
    showTableNumber: settings.receipt.showTableNumber,
    taxRoundingMode: ((settings.receipt.taxRoundingMode as 'half_up' | 'truncate') ?? 'half_up'),
    footer: settings.receipt.footer ?? '',
    showReceiptCode: true,
    showDateTime: true,
    showStaffName: true,
    showFooter: true,
    showItemNotes: true,
    taxRatePercent: 10,
    businessLogo: settings.store.logo ?? '',
    logoPosition: 'left',
    headerTitle: (settings.store.name ? settings.store.name.toUpperCase() : 'KASIR.MU RESTAURANT').slice(0, MAX_HEADER_TITLE_LENGTH),
    headerLine1: (settings.store.address ?? '').slice(0, MAX_HEADER_LINE_LENGTH),
    headerLine2: '',
    marginTop: Math.max(3, settings.receipt.marginTop || 5),
    marginBottom: Math.max(3, settings.receipt.marginBottom || 8),
    marginLeft: Math.max(3, settings.receipt.marginLeft || 3),
    marginRight: Math.max(3, settings.receipt.marginRight || 3),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function primaryPrinterBaseValues(
  hwProfile: ReturnType<typeof useTerminalHardware>['profile'],
): Pick<ReceiptFormValues, 'printerConnection' | 'printerDevicePath' | 'printerPaperSize'> {
  const hwP = hwProfile?.hardware.printer;
  return {
    printerConnection: hwP?.connection ?? 'auto',
    printerDevicePath: hwP?.devicePath ?? '',
    printerPaperSize: hwP?.paperSize === '58' ? '58' : '80',
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function kitchenPrinterBaseValues(
  hwProfile: ReturnType<typeof useTerminalHardware>['profile'],
): Pick<ReceiptFormValues, 'kitchenConnection' | 'kitchenDevicePath'> {
  const hwKp = hwProfile?.hardware.kitchenPrinter;
  return {
    kitchenConnection: hwKp?.connection ?? 'disabled',
    kitchenDevicePath: hwKp?.devicePath ?? '',
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function printerBaseValues(
  hwProfile: ReturnType<typeof useTerminalHardware>['profile'],
): Pick<ReceiptFormValues,
  'printerConnection' | 'printerDevicePath' | 'printerPaperSize' | 'kitchenConnection' | 'kitchenDevicePath'> {
  return {
    ...primaryPrinterBaseValues(hwProfile),
    ...kitchenPrinterBaseValues(hwProfile),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function initialReceiptFormValues(
  settings: InitialReceiptSettings,
  hwProfile: ReturnType<typeof useTerminalHardware>['profile'],
  resolvedStoreId: string,
): ReceiptFormValues {
  const values: ReceiptFormValues = {
    ...receiptBaseValues(settings),
    ...printerBaseValues(hwProfile),
  };
  // Overlay extra toggles from local preferences (localStorage). The printer
  // fields above are seeded from the hardware profile here and re-seeded by
  // the hardware effect when the profile arrives.
  try {
    overlayLocalHeaderPrefs(values, resolvedStoreId);
    overlayLocalTogglePrefs(values, settings, resolvedStoreId);
  } catch {
    // LocalStorage unavailable, keep defaults
  }
  return values;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyRemoteHeaderPrefs(
  p: Record<string, string | undefined>,
  setters: ReceiptFormSetters,
  originals: ReceiptFormValues,
  resolvedStoreId: string,
): void {
  if (p['resto_rcpt_header_title'] !== undefined) {
    const v = p['resto_rcpt_header_title'].slice(0, MAX_HEADER_TITLE_LENGTH);
    setters.setHeaderTitle(v);
    originals.headerTitle = v;
    writeScoped('resto_rcpt_header_title', resolvedStoreId, v);
  }
  if (p['resto_rcpt_header_line1'] !== undefined) {
    const v = p['resto_rcpt_header_line1'].slice(0, MAX_HEADER_LINE_LENGTH);
    setters.setHeaderLine1(v);
    originals.headerLine1 = v;
    writeScoped('resto_rcpt_header_line1', resolvedStoreId, v);
  }
  if (p['resto_rcpt_header_line2'] !== undefined) {
    const v = p['resto_rcpt_header_line2'].slice(0, MAX_HEADER_LINE_LENGTH);
    setters.setHeaderLine2(v);
    originals.headerLine2 = v;
    writeScoped('resto_rcpt_header_line2', resolvedStoreId, v);
  }
  if (p['resto_rcpt_logo_pos'] && ['top', 'left', 'right'].includes(p['resto_rcpt_logo_pos'])) {
    const v = p['resto_rcpt_logo_pos'] as ReceiptLogoPosition;
    setters.setLogoPosition(v);
    originals.logoPosition = v;
    writeScoped('resto_rcpt_logo_pos', resolvedStoreId, v);
  }
  if (p['resto_rcpt_font_size'] && ['very_small', 'small', 'medium', 'large'].includes(p['resto_rcpt_font_size'])) {
    const v = p['resto_rcpt_font_size'] as ReceiptFontSize;
    setters.setFontSize(v);
    originals.fontSize = v;
    writeScoped('resto_rcpt_font_size', resolvedStoreId, v);
  }
  if (p['resto_rcpt_logo']) {
    setters.setBusinessLogo(p['resto_rcpt_logo']);
    originals.businessLogo = p['resto_rcpt_logo'];
    writeScoped('resto_rcpt_logo', resolvedStoreId, p['resto_rcpt_logo']);
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyRemoteTogglePrefs(
  p: Record<string, string | undefined>,
  setters: ReceiptFormSetters,
  originals: ReceiptFormValues,
  resolvedStoreId: string,
): void {
  if (p['resto_rcpt_show_code'] !== undefined) {
    const v = p['resto_rcpt_show_code'] === 'true';
    setters.setShowReceiptCode(v);
    originals.showReceiptCode = v;
    writeScoped('resto_rcpt_show_code', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_show_dt'] !== undefined) {
    const v = p['resto_rcpt_show_dt'] === 'true';
    setters.setShowDateTime(v);
    originals.showDateTime = v;
    writeScoped('resto_rcpt_show_dt', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_show_staff'] !== undefined) {
    const v = p['resto_rcpt_show_staff'] === 'true';
    setters.setShowStaffName(v);
    originals.showStaffName = v;
    writeScoped('resto_rcpt_show_staff', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_show_footer'] !== undefined) {
    const v = p['resto_rcpt_show_footer'] === 'true';
    setters.setShowFooter(v);
    originals.showFooter = v;
    writeScoped('resto_rcpt_show_footer', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_show_item_notes'] !== undefined) {
    const v = p['resto_rcpt_show_item_notes'] === 'true';
    setters.setShowItemNotes(v);
    originals.showItemNotes = v;
    writeScoped('resto_rcpt_show_item_notes', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_thousands_sep'] !== undefined) {
    const v = p['resto_rcpt_thousands_sep'] === 'true';
    setters.setShowThousandsSeparator(v);
    originals.showThousandsSeparator = v;
    writeScoped('resto_rcpt_thousands_sep', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_show_decimals'] !== undefined) {
    const v = p['resto_rcpt_show_decimals'] === 'true';
    setters.setShowDecimals(v);
    originals.showDecimals = v;
    writeScoped('resto_rcpt_show_decimals', resolvedStoreId, String(v));
  }
  if (p['resto_rcpt_tax_rate'] !== undefined) {
    const parsed = Number(p['resto_rcpt_tax_rate']);
    if (!isNaN(parsed)) {
      const v = clamp(parsed, 0, 100);
      setters.setTaxRatePercent(v);
      originals.taxRatePercent = v;
      writeScoped('resto_rcpt_tax_rate', resolvedStoreId, String(v));
    }
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyRemoteReceiptPrefs(
  prefs: Record<string, string | undefined>,
  setters: ReceiptFormSetters,
  originals: ReceiptFormValues,
  resolvedStoreId: string,
): void {
  try {
    applyRemoteHeaderPrefs(prefs, setters, originals, resolvedStoreId);
    applyRemoteTogglePrefs(prefs, setters, originals, resolvedStoreId);
  } catch {
    // LocalStorage write is best-effort write-through cache; memory state is authoritative
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function overlayScopedValue<K extends keyof ReceiptFormValues>(
  setValue: Dispatch<SetStateAction<ReceiptFormValues[K]>>,
  originalsRef: { current: ReceiptFormValues | null },
  key: K,
  value: ReceiptFormValues[K],
): void {
  setValue((cur) => {
    if (originalsRef.current && cur === originalsRef.current[key]) {
      originalsRef.current[key] = value;
      return value;
    }
    return cur;
  });
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyScopedReceiptFormat(
  eff: Awaited<ReturnType<typeof getReceiptFormatScoped>>,
  setters: ReceiptFormSetters,
  originalsRef: { current: ReceiptFormValues | null },
): void {
  const l = eff.layout;
  const overlays: Array<() => void> = [];
  const add = <K extends keyof ReceiptFormValues>(
    setValue: Dispatch<SetStateAction<ReceiptFormValues[K]>>,
    key: K,
    value: ReceiptFormValues[K] | null | undefined,
  ) => {
    if (value !== null && value !== undefined) {
      overlays.push(() => overlayScopedValue(setValue, originalsRef, key, value));
    }
  };
  add(setters.setPaperWidth, 'paperWidth', l.paperWidthMm == null ? null : l.paperWidthMm <= 58 ? 'narrow' : 'standard');
  add(setters.setMarginTop, 'marginTop', l.marginTopMm == null ? null : Math.max(3, l.marginTopMm));
  add(setters.setMarginBottom, 'marginBottom', l.marginBottomMm == null ? null : Math.max(3, l.marginBottomMm));
  add(setters.setMarginLeft, 'marginLeft', l.marginLeftMm == null ? null : Math.max(3, l.marginLeftMm));
  add(setters.setMarginRight, 'marginRight', l.marginRightMm == null ? null : Math.max(3, l.marginRightMm));
  add(setters.setShowTableNumber, 'showTableNumber', l.showTableNumber);
  add(setters.setFooter, 'footer', l.footerNote);
  if (eff.content) {
    add(setters.setShowTax, 'showTax', eff.content.showTax);
    add(setters.setShowCurrency, 'showCurrency', eff.content.showCurrency);
  }
  for (const overlay of overlays) overlay();
}

interface ReceiptSaveInput {
  sessionToken: string;
  values: ReceiptFormValues;
  decimalSeparator: Parameters<typeof setReceiptSettingsScoped>[1]['decimalSeparator'];
  currency: string;
  tablesEnabled: boolean;
  receiptWorkspaceId: string | null;
  effectiveTerminalId: string;
  hw: ReturnType<typeof useTerminalHardware>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function scopedLayoutSaveTask(input: ReceiptSaveInput): Promise<unknown> | null {
  if (!input.receiptWorkspaceId) return null;
  const { values, tablesEnabled } = input;
  return setReceiptLayoutScoped(input.sessionToken, input.receiptWorkspaceId, {
    paperWidthMm: values.paperWidth === 'narrow' ? 58 : 80,
    marginTopMm: values.marginTop,
    marginBottomMm: values.marginBottom,
    marginLeftMm: values.marginLeft,
    marginRightMm: values.marginRight,
    showLogo: null,
    printCopies: null,
    showTableNumber: tablesEnabled ? values.showTableNumber : false,
    footerNote: values.showFooter ? values.footer : '',
  });
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function buildReceiptSaveTasks(input: ReceiptSaveInput): Promise<unknown>[] {
  const { sessionToken, values, tablesEnabled } = input;
  const tasks: Promise<unknown>[] = [];

  // 1. Save workspace receipt format settings
  tasks.push(
    setReceiptSettingsScoped(sessionToken, {
      showCurrency: values.showCurrency,
      decimalSeparator: input.decimalSeparator,
      showTax: values.showTax,
      footer: values.showFooter ? values.footer : '',
      paperWidth: values.paperWidth,
      showTableNumber: tablesEnabled ? values.showTableNumber : false,
      marginTop: values.marginTop,
      marginBottom: values.marginBottom,
      marginLeft: values.marginLeft,
      marginRight: values.marginRight,
      taxRoundingMode: values.taxRoundingMode,
    }),
  );

  // 2. Save the SCOPED layout (the layer the printed receipt actually
  //    resolves through, shared with Settings → Business Defaults). Only
  //    the fields this screen owns are written; null leaves the other
  //    layers untouched. Skipped when no workspace scope was resolved, so
  //    the legacy write above remains the sole (fallback) writer.
  const scopedTask = scopedLayoutSaveTask(input);
  if (scopedTask) tasks.push(scopedTask);

  // 3. Save device hardware profile
  if (input.effectiveTerminalId && input.hw.profile) {
    tasks.push(input.hw.save());
  }

  // 3b. Persist the digit-grouping choice where the PRINTED receipt reads it.
  //     `currency.thousands_separator` is the printer's own key (receipt.rs:236
  //     via ReceiptConfig.grouping); the localStorage key written below lives
  //     only in the browser and cannot reach a thermal printer.
  tasks.push(
    setSettingScoped(
      sessionToken,
      'currency.thousands_separator',
      values.showThousandsSeparator ? (input.currency === 'IDR' ? 'dot' : 'comma') : 'none',
    ),
  );

  // 4. Save extended toggles & preferences
  tasks.push(
    setUserPreferencesScoped(sessionToken, [
      { key: 'resto_rcpt_header_title', value: values.headerTitle },
      { key: 'resto_rcpt_header_line1', value: values.headerLine1 },
      { key: 'resto_rcpt_header_line2', value: values.headerLine2 },
      { key: 'resto_rcpt_font_size', value: values.fontSize },
      { key: 'resto_rcpt_show_code', value: String(values.showReceiptCode) },
      { key: 'resto_rcpt_show_dt', value: String(values.showDateTime) },
      { key: 'resto_rcpt_show_staff', value: String(values.showStaffName) },
      { key: 'resto_rcpt_show_footer', value: String(values.showFooter) },
      { key: 'resto_rcpt_show_item_notes', value: String(values.showItemNotes) },
      { key: 'resto_rcpt_thousands_sep', value: String(values.showThousandsSeparator) },
      { key: 'resto_rcpt_show_decimals', value: String(values.showDecimals) },
      { key: 'resto_rcpt_tax_rate', value: String(values.taxRatePercent) },
      { key: 'resto_rcpt_logo', value: values.businessLogo },
      { key: 'resto_rcpt_logo_pos', value: values.logoPosition },
    ]),
  );
  return tasks;
}

interface TestPrintReportInput {
  code: TestPrintCode;
  detail?: string | undefined;
  messageOverride?: string | undefined;
  titleKey: string;
  type: 'error' | 'success' | 'warning';
  l10n: L10n;
  addToast: ReturnType<typeof useToast>['addToast'];
  testPrintMessage: ReceiptsView['testPrintMessage'];
  setTestPrintResult?: Dispatch<SetStateAction<TestPrintResult | null>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reportTestPrintResult(input: TestPrintReportInput): void {
  const res = formatTestPrintResult(input.code, input.detail);
  input.setTestPrintResult?.({ ...res, timestamp: Date.now() });
  input.addToast({
    title: `[${res.code}] ${input.l10n.getString(input.titleKey)}`,
    message: input.messageOverride ?? input.testPrintMessage(res),
    type: input.type,
  });
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function receiptTierFlags(caps: ReturnType<typeof useSubscription>['caps']): { isFreeTier: boolean; hasKdsFeature: boolean } {
  return {
    isFreeTier: !caps || caps.tier === 'free',
    hasKdsFeature: caps
      ? (caps.maxKdsScreens === null || caps.maxKdsScreens > 0 || tierSatisfies(caps.tier, 'pro'))
      : true,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function decimalSeparatorFor(currency: string, configured: string): DecimalSeparator {
  return (currency || 'IDR') === 'IDR' ? 'comma' : ((configured as DecimalSeparator) ?? 'dot');
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptsLoadErrorBanner({ view }: { view: ReceiptsView }) {
  const { loadFailed, hw, receiptInitializedRef, hwInitializedRef, setReloadNonce } = view;
  return (
    <>
    {/* Load failure (F4): shown instead of trusting the controls. Retry clears
        the one-shot init guards so the effects re-run.

        BOTH guards are cleared, and BOTH failures are covered. The prefs failure
        clears `receiptInitializedRef` and re-runs the prefs effect via
        `reloadNonce`; the hardware failure needs `hwInitializedRef` cleared AND a
        fresh `hw.reload()`, because `hw.loadFailed` is only ever cleared by a
        successful load (hooks/useTerminalHardware.ts:258) and nothing else in this
        screen re-ran one. Without the second clause a single transient IPC failure
        disabled Save permanently (see :1503) with no way back — the same trap the
        three sibling cards already avoid (TerminalPreferencesCard.tsx:290,
        WorkspaceRestaurantPosSettings.tsx:440, WorkspaceStorePosSettings.tsx:487). */}
    {(loadFailed || hw.loadFailed) && (
      <div className="settings-error-banner" role="alert" data-testid="restaurant-receipts-load-error">
        <span>
          <Localized id="restaurant-settings-error-load">
            <span>Failed to load restaurant settings</span>
          </Localized>
        </span>
        <button
          type="button"
          className="btn btn--secondary btn--sm"
          data-testid="restaurant-receipts-retry-btn"
          onClick={() => {
            receiptInitializedRef.current = false;
            // The hardware profile seeds the printer fields through its OWN effect
            // (the one guarded on hwInitializedRef), so its guard has to be cleared too
            // or a successful re-read would leave those fields holding the failure-era
            // defaults. This comment described that clearing and the LINE WAS MISSING:
            // `hw.reload()` alone re-reads the profile, but the seeding effect returns
            // early on the still-true ref, so Save stayed disabled (`hw.loadFailed`
            // clears on a successful load, `!hw.profile` does not) for the session.
            hwInitializedRef.current = false;
            hw.reload();
            setReloadNonce((n) => n + 1);
          }}
        >
          <Localized id="retry"><span>Retry</span></Localized>
        </button>
      </div>
    )}

    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptsHeaderActions({ view }: { view: ReceiptsView }) {
  const { loadFailed, hw, dirty, saving, handleSave, sessionToken } = view;
  return (
    <>
    <div className="restaurant-settings-header-actions">
      <span
        className="restaurant-settings-header-dirty"
        style={{ color: dirty ? 'var(--color-warning)' : 'var(--color-fg-muted)' }}
      >
        {/* A failed load must not claim "All changes saved" (F4). */}
        {loadFailed ? null : dirty ? (
          <Localized id="restaurant-unsaved-changes">Unsaved changes</Localized>
        ) : (
          <Localized id="restaurant-all-saved">All changes saved</Localized>
        )}
      </span>
      <button
        type="button"
        className={`btn btn--primary btn--md resto-anim-btn ${saving ? 'resto-anim-btn--loading' : ''}`}
        disabled={!dirty || saving || loadFailed || hw.loadFailed || !sessionToken}
        aria-busy={saving || undefined}
        onClick={handleSave}
        data-testid="restaurant-receipts-save-btn"
      >
        <span className="resto-anim-btn__spinner-wrap" aria-hidden="true">
          <span className="resto-anim-btn__spinner" />
        </span>
        <span className="resto-anim-btn__content">
          <Localized id="save">Save Changes</Localized>
        </span>
      </button>
    </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptsHeader({ view }: { view: ReceiptsView }) {
  const { l10n, onBack, handleRequestBack } = view;
  return (
    <>
  <header className="restaurant-settings-header" data-testid="restaurant-receipts-header">
    <div className="restaurant-settings-header-lead">
      {onBack && (
        <button
          type="button"
          className="restaurant-settings-back-btn"
          onClick={handleRequestBack}
          aria-label={requiredLocalized(l10n, 'back')}
          data-testid="restaurant-receipts-back-btn"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            width="18"
            height="18"
            aria-hidden="true"
          >
            <line x1="19" y1="12" x2="5" y2="12" />
            <polyline points="12 19 5 12 12 5" />
          </svg>
        </button>
      )}
      <div className="restaurant-settings-header-title-group">
        <span
          className="restaurant-settings-header-icon"
          data-testid="restaurant-receipts-icon"
          aria-hidden="true"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            width="20"
            height="20"
            aria-hidden="true"
          >
            <path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z" />
            <path d="M8 7h8M8 11h8M8 15h5" />
          </svg>
        </span>
        <Localized id="restaurant-receipts-title">
          <h1 className="restaurant-settings-title" data-testid="restaurant-receipts-title">
            Receipt &amp; Printer Settings
          </h1>
        </Localized>
      </div>
    </div>

    <ReceiptsLoadErrorBanner view={view} />
    <ReceiptsHeaderActions view={view} />
  </header>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptPreviewTabs({ view }: { view: ReceiptsView }) {
  const { l10n, previewMode, setPreviewMode } = view;
  return (
    <>
  <div className="restaurant-preview-header-bar">
    <div className="restaurant-preview-tabs" role="tablist" aria-label={requiredLocalized(l10n, 'restaurant-preview-tabs-aria')}>
      <button
        type="button"
        role="tab"
        aria-selected={previewMode === 'customer'}
        className={`restaurant-preview-tab ${previewMode === 'customer' ? 'active' : ''}`}
        onClick={() => setPreviewMode('customer')}
        data-testid="restaurant-preview-tab-customer"
      >
        <Localized id="restaurant-preview-tab-customer">Customer Receipt</Localized>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={previewMode === 'kitchen'}
        className={`restaurant-preview-tab ${previewMode === 'kitchen' ? 'active' : ''}`}
        onClick={() => setPreviewMode('kitchen')}
        data-testid="restaurant-preview-tab-kitchen"
      >
        <Localized id="restaurant-preview-tab-kitchen">Kitchen Chit (KOT)</Localized>
      </button>
    </div>
    <span className="restaurant-preview-badge">
      <Localized id="restaurant-preview-live-badge">Live Preview</Localized>
    </span>
  </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function KitchenChitPreview({ view }: { view: ReceiptsView }) {
  const { showTableNumber, showItemNotes, tablesEnabled, staffDisplayName } = view;
  return (
  <div className="resto-receipt-kitchen-chit" data-testid="receipt-preview-kitchen-chit">
    <div className="resto-receipt-center resto-receipt-kot-header">
      <div className="resto-receipt-kot-badge">
        <Localized id="restaurant-preview-kot-title">*** KITCHEN ORDER TICKET (KOT) ***</Localized>
      </div>
      <div className="resto-receipt-table-large">
        {tablesEnabled && showTableNumber ? 'TABLE 1' : 'ORDER #42'}
      </div>
      <div className="resto-receipt-kot-meta">
        <span>{new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}</span>
        <span>·</span>
        <span>{staffDisplayName}</span>
        <span>·</span>
        <Localized id="restaurant-preview-kot-pax" vars={{ count: 3 }}>
          <span>Pax: 3</span>
        </Localized>
      </div>
      <div className="resto-receipt-divider" />
    </div>

    <div className="resto-receipt-kot-course">
      <Localized id="restaurant-preview-course-appetizer">
        <div className="resto-receipt-kot-course-title">-- APPETIZER --</div>
      </Localized>
      <div className="resto-receipt-kot-item">
        <span className="resto-receipt-kot-qty">1x</span>
        <Localized id="restaurant-preview-item-lumpia">
          <span className="resto-receipt-kot-name">Lumpia Goreng</span>
        </Localized>
      </div>
    </div>

    <div className="resto-receipt-kot-course">
      <Localized id="restaurant-preview-course-main">
        <div className="resto-receipt-kot-course-title">-- MAIN COURSE --</div>
      </Localized>
      <div className="resto-receipt-kot-item">
        <span className="resto-receipt-kot-qty">2x</span>
        <Localized id="restaurant-preview-item-nasgor">
          <span className="resto-receipt-kot-name">Nasi Goreng Spesial</span>
        </Localized>
      </div>
      {showItemNotes && (
        <div className="resto-receipt-kot-note">* Pedas level 3, tanpa timun</div>
      )}
    </div>

    <div className="resto-receipt-kot-course">
      <Localized id="restaurant-preview-course-beverage">
        <div className="resto-receipt-kot-course-title">-- BEVERAGE --</div>
      </Localized>
      <div className="resto-receipt-kot-item">
        <span className="resto-receipt-kot-qty">2x</span>
        <Localized id="restaurant-preview-item-esteh">
          <span className="resto-receipt-kot-name">Es Teh Manis</span>
        </Localized>
      </div>
    </div>

    <div className="resto-receipt-divider" />
    <div className="resto-receipt-center resto-receipt-kot-footer">
      <Localized id="restaurant-preview-kot-end">*** END OF KOT ***</Localized>
    </div>
  </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function receiptMetadataCells(view: ReceiptsView): {
  row1Left: ReactNode; row1Right: ReactNode; row2Left: ReactNode; row2Right: ReactNode;
} {
  const { tablesEnabled, showTableNumber, showStaffName, staffDisplayName, showReceiptCode, showDateTime } = view;
  const hasTablePill = tablesEnabled && showTableNumber;
  const tablePill = hasTablePill ? (
    <Localized id="restaurant-preview-table-pill">
      <span className="resto-receipt-table-pill">TABLE 4</span>
    </Localized>
  ) : null;
  const staffSpan = showStaffName ? <span>{staffDisplayName}</span> : null;
  const codeSpan = showReceiptCode ? <span>01-01-260929-01-000042</span> : null;
  const dateSpan = showDateTime ? <span>29/09/2026 21:15</span> : null;

  if (showDateTime) {
    return { row1Left: dateSpan, row1Right: staffSpan, row2Left: codeSpan, row2Right: tablePill };
  }
  // When datetime is not enabled, use the first row
  if (staffSpan) {
    return { row1Left: codeSpan, row1Right: staffSpan, row2Left: null, row2Right: tablePill };
  }
  return { row1Left: codeSpan, row1Right: tablePill, row2Left: null, row2Right: null };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptMetadataRows({ view }: { view: ReceiptsView }) {
  const { row1Left, row1Right, row2Left, row2Right } = receiptMetadataCells(view);
  const hasRow1 = row1Left !== null || row1Right !== null;
  const hasRow2 = row2Left !== null || row2Right !== null;

  if (!hasRow1 && !hasRow2) return null;

  return (
    <div className="resto-receipt-center">
      {hasRow1 && (
        <div className="resto-receipt-meta">
          {row1Left || <span />}
          {row1Right || <span />}
        </div>
      )}
      {hasRow2 && (
        <div className="resto-receipt-meta" style={{ marginTop: '2px' }}>
          {row2Left || <span />}
          {row2Right || <span />}
        </div>
      )}
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptHeaderText({ view }: { view: ReceiptsView }) {
  const { headerTitle, headerLine1, headerLine2, settings } = view;
  return (
    <>
      <div className="resto-receipt-store-title">
        {headerTitle.trim() || (settings.store.name ? settings.store.name.toUpperCase() : 'KASIR.MU RESTAURANT')}
      </div>
      {headerLine1.trim() && (
        <div className="resto-receipt-header-line">
          {headerLine1.trim()}
        </div>
      )}
      {headerLine2.trim() && (
        <div className="resto-receipt-header-line">
          {headerLine2.trim()}
        </div>
      )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptStoreHeaderPreview({ view }: { view: ReceiptsView }) {
  const { businessLogo, logoPosition, l10n } = view;
  return (
    <>
  {/* Store Header with Logo */}
  {businessLogo ? (
    logoPosition === 'top' ? (
      <div className="resto-receipt-center">
        <div className="resto-receipt-logo-wrap">
          <img src={businessLogo} alt={l10n.getString('restaurant-logo-preview-alt')} className="resto-receipt-logo" />
        </div>
        <ReceiptHeaderText view={view} />
      </div>
    ) : (
      <div className={`resto-receipt-header-row ${logoPosition === 'right' ? 'resto-receipt-header-row--right' : ''}`}>
        <div className="resto-receipt-header-logo-col">
          <img src={businessLogo} alt={l10n.getString('restaurant-logo-preview-alt')} className="resto-receipt-logo" />
        </div>
        <div className="resto-receipt-header-text-col">
          <ReceiptHeaderText view={view} />
        </div>
      </div>
    )
  ) : (
    <div className="resto-receipt-center">
      <ReceiptHeaderText view={view} />
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptItemsTotalsPreview({ view }: { view: ReceiptsView }) {
  const { showTax, showItemNotes, taxRatePercent, formatPrice, sampleItem1Price, sampleItem2Price, sampleItem3Price, sampleSubtotal, sampleTax, sampleTotal, sampleCash, sampleChange } = view;
  return (
    <>
  {/* Line Items */}
  <div className="resto-receipt-item-row">
    <span className="resto-receipt-item-name">1x Nasi Goreng Spesial</span>
    <span className="resto-receipt-item-price">{formatPrice(sampleItem1Price)}</span>
  </div>
  {showItemNotes && (
    <div className="resto-receipt-item-note">pedas</div>
  )}
  <div className="resto-receipt-item-row">
    <span className="resto-receipt-item-name">2x Es Teh Manis</span>
    <span className="resto-receipt-item-price">{formatPrice(sampleItem2Price)}</span>
  </div>
  <div className="resto-receipt-item-row">
    <span className="resto-receipt-item-name">1x Ayam Bakar Madu</span>
    <span className="resto-receipt-item-price">{formatPrice(sampleItem3Price)}</span>
  </div>

  <div className="resto-receipt-divider" />

  {/* Totals */}
  <div className="resto-receipt-totals-block">
    <div className="resto-receipt-total-row">
      <Localized id="subtotal">
        <span>Subtotal</span>
      </Localized>
      <span>{formatPrice(sampleSubtotal)}</span>
    </div>
    {showTax && (
      <div className="resto-receipt-total-row">
        <Localized id="restaurant-preview-tax-line" vars={{ rate: taxRatePercent }}>
          <span>PB1/TAX ({taxRatePercent}%)</span>
        </Localized>
        <span>{formatPrice(sampleTax)}</span>
      </div>
    )}
    <div className="resto-receipt-divider" />
    <div className="resto-receipt-total-row resto-receipt-grand-total">
      <Localized id="total">
        <span>TOTAL</span>
      </Localized>
      <span>{formatPrice(sampleTotal)}</span>
    </div>
    <div className="resto-receipt-total-row resto-receipt-tender-row">
      <Localized id="restaurant-tender-cash">
        <span>Cash</span>
      </Localized>
      <span>{formatPrice(sampleCash)}</span>
    </div>
    <div className="resto-receipt-total-row resto-receipt-tender-row">
      <Localized id="restaurant-tender-change">
        <span>Change</span>
      </Localized>
      <span>{formatPrice(sampleChange)}</span>
    </div>
  </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptFooterPreview({ view }: { view: ReceiptsView }) {
  const { footer, showFooter, l10n, isFreeTier } = view;
  return (
    <>
  {/* Footer note */}
  {showFooter && (
    <>
      <div className="resto-receipt-divider" />
      <div className={`resto-receipt-footer-text ${!footer.trim() ? 'resto-receipt-footer-text--placeholder' : ''}`}>
        {footer.trim()
          ? footer
          : requiredLocalized(l10n, 'restaurant-footer-placeholder')}
      </div>
    </>
  )}

  {/* Free Tier Watermark */}
  {isFreeTier && (
    <div className="resto-receipt-watermark">
      <span>kasir.mu</span>
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CustomerReceiptPreview({ view }: { view: ReceiptsView }) {
  return (
    <>
      <ReceiptStoreHeaderPreview view={view} />
      {/* Metadata (Date/Time, Staff, Code, Table) */}
      <ReceiptMetadataRows view={view} />
      <div className="resto-receipt-divider" />
      <ReceiptItemsTotalsPreview view={view} />
      <ReceiptFooterPreview view={view} />
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptPreviewPaper({ view }: { view: ReceiptsView }) {
  const { paperWidth, fontSize, marginTop, marginBottom, marginLeft, marginRight, previewMode } = view;
  return (
    <>
  {/* Thermal Paper Container */}
  <div className="resto-receipt-paper-wrapper">
    <div
      className={`resto-receipt-paper resto-receipt-paper--${paperWidth === 'narrow' ? '58mm' : '80mm'} ${fontSizeClass(fontSize)}`}
      style={{
        paddingTop: `${marginTop}mm`,
        paddingBottom: `${marginBottom}mm`,
        paddingLeft: `${marginLeft}mm`,
        paddingRight: `${marginRight}mm`,
      }}
    >
      <div className="resto-receipt-printable-area">
            {previewMode === 'kitchen' ? <KitchenChitPreview view={view} /> : <CustomerReceiptPreview view={view} />}
          </div>
        </div>
      </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptPreviewActions({ view }: { view: ReceiptsView }) {
  const { paperWidth, approxCols, printableAreaMm, testingPrint, handleTestPrint, testingKitchenChit, handleTestKitchenChit, testingDrawer, handleTestDrawer, testPrintResult, testPrintMessage } = view;
  return (
    <>
  {/* Printable HUD Status */}
  <div className="resto-preview-hud" aria-live="polite">
    {/* The SAME keys the selector below resolves — this HUD used to carry its
        own English literals ('58 mm Roll' / '80 mm Roll'), so an Indonesian
        build showed the operator a localized choice and an untranslated echo
        of it in the same glance. */}
    <span className="resto-preview-hud-tag">
      {paperWidth === 'narrow' ? (
        <Localized id="restaurant-preview-paper-width-narrow">58 mm (Compact)</Localized>
      ) : (
        <Localized id="restaurant-preview-paper-width-standard">80 mm (Standard)</Localized>
      )}
    </span>
    <Localized
      id="restaurant-preview-print-area"
      vars={{ mm: String(printableAreaMm), cols: String(approxCols) }}
    >
      <span>
        {'Area: '}{printableAreaMm} mm (~{approxCols} cols)
      </span>
    </Localized>
  </div>

  {/* Test Print Button under preview — animated centered loading replacing text */}
  <button
    type="button"
    className={`resto-test-print-btn resto-anim-btn ${testingPrint ? 'resto-anim-btn--loading' : ''}`}
    disabled={testingPrint}
    aria-busy={testingPrint || undefined}
    onClick={handleTestPrint}
    data-testid="restaurant-receipts-test-print-btn"
  >
    <span className="resto-anim-btn__spinner-wrap" aria-hidden="true">
      <span className="resto-anim-btn__spinner" />
    </span>
    <span className="resto-anim-btn__content resto-test-print-label">
      <svg
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        width="16"
        height="16"
        aria-hidden="true"
      >
        <polyline points="6 9 6 2 18 2 18 9" />
        <path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2" />
        <rect x="6" y="14" width="12" height="8" />
      </svg>
      <Localized id="restaurant-test-print">Test Print Receipt</Localized>
    </span>
  </button>

  {/* Test Kitchen Chit Button under preview */}
  <button
    type="button"
    className={`resto-test-print-btn resto-anim-btn ${testingKitchenChit ? 'resto-anim-btn--loading' : ''}`}
    disabled={testingKitchenChit}
    aria-busy={testingKitchenChit || undefined}
    onClick={handleTestKitchenChit}
    data-testid="restaurant-receipts-preview-test-chit-btn"
  >
    <span className="resto-anim-btn__spinner-wrap" aria-hidden="true">
      <span className="resto-anim-btn__spinner" />
    </span>
    <span className="resto-anim-btn__content resto-test-print-label">
      <svg
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        width="16"
        height="16"
        aria-hidden="true"
      >
        <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
        <polyline points="14 2 14 8 20 8" />
        <line x1="16" y1="13" x2="8" y2="13" />
        <line x1="16" y1="17" x2="8" y2="17" />
        <polyline points="10 9 9 9 8 9" />
      </svg>
      <Localized id="restaurant-test-kitchen-chit">Print Test Chit</Localized>
    </span>
  </button>

  {/* Test Cash Drawer Button */}
  <button
    type="button"
    className={`resto-test-print-btn resto-anim-btn ${testingDrawer ? 'resto-anim-btn--loading' : ''}`}
    disabled={testingDrawer}
    aria-busy={testingDrawer || undefined}
    onClick={handleTestDrawer}
    data-testid="restaurant-receipts-test-drawer-btn"
  >
    <span className="resto-anim-btn__spinner-wrap" aria-hidden="true">
      <span className="resto-anim-btn__spinner" />
    </span>
    <span className="resto-anim-btn__content resto-test-print-label">
      <svg
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        width="16"
        height="16"
        aria-hidden="true"
      >
        <rect x="2" y="4" width="20" height="16" rx="2" />
        <line x1="2" y1="12" x2="22" y2="12" />
        <circle cx="12" cy="16" r="1.5" />
      </svg>
      <Localized id="restaurant-test-drawer">Test Cash Drawer</Localized>
    </span>
  </button>

  {/* Test Print Result Status Card */}
  {testPrintResult && (
    <div
      className={`resto-test-print-status resto-test-print-status--${testPrintResult.type}`}
      role="status"
      aria-live="polite"
      data-testid="restaurant-receipts-test-print-status"
    >
      <div className="resto-test-print-status__badge-row">
        <span className="resto-test-print-status__badge">
          {testPrintResult.code}
        </span>
        <span className="resto-test-print-status__label">
          {testPrintResult.type === 'success' ? 'SUCCESS' : 'ERROR'}
        </span>
      </div>
      <p className="resto-test-print-status__msg">
        {testPrintMessage(testPrintResult)}
      </p>
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptPreviewColumn({ view }: { view: ReceiptsView }) {
  const { l10n } = view;
  return (
    <>
  {/* ── Left Column: Live Accurate Thermal Receipt Preview ── */}
  <aside
    className="restaurant-preview-column"
    aria-label={requiredLocalized(l10n, 'restaurant-preview-title')}
  >
    <div className="restaurant-preview-card noise-dither">
          <ReceiptPreviewTabs view={view} />
          <ReceiptPreviewPaper view={view} />
          <ReceiptPreviewActions view={view} />
        </div>
      </aside>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaperLayoutCard({ view }: { view: ReceiptsView }) {
  const { paperWidth, fontSize, marginTop, marginBottom, marginLeft, marginRight, setPaperWidth, setFontSize, setMarginTop, setMarginBottom, setMarginLeft, setMarginRight, l10n } = view;
  return (
    <>
  {/* ── Card 1: Paper & Layout ────────────────────────── */}
  <Card
    shadow="sm"
    header={
      <div className="restaurant-settings-card-header">
        <div>
          <h2 className="settings-section-title">
            <Localized id="restaurant-paper-layout-heading">Paper &amp; Layout</Localized>
          </h2>
          <p>
            <Localized id="restaurant-paper-layout-sub">Paper width, font scale, and margins</Localized>
          </p>
        </div>
      </div>
    }
  >
    {/* Paper Width Segmented Control */}
    <div style={{ marginBottom: 'var(--space-3)' }}>
      <div className="resto-toggle-title" style={{ marginBottom: '6px' }}>
        <Localized id="workspace-pos-paper-width">Paper Width</Localized>
      </div>
      <div className="resto-segmented-group" role="group" aria-label={requiredLocalized(l10n, 'workspace-pos-paper-width')}>
        <button
          type="button"
          className={`resto-segmented-btn ${paperWidth === 'narrow' ? 'resto-segmented-btn--active' : ''}`}
          onClick={() => setPaperWidth('narrow')}
        >
          <Localized id="restaurant-preview-paper-width-narrow">58 mm (Compact)</Localized>
        </button>
        <button
          type="button"
          className={`resto-segmented-btn ${paperWidth === 'standard' ? 'resto-segmented-btn--active' : ''}`}
          onClick={() => setPaperWidth('standard')}
        >
          <Localized id="restaurant-preview-paper-width-standard">80 mm (Standard)</Localized>
        </button>
      </div>
    </div>

    {/* Font Size Segmented Control (Very Small, Small, Medium, Large) */}
    <div style={{ marginBottom: 'var(--space-3)' }}>
      <div className="resto-toggle-title" style={{ marginBottom: '6px' }}>
        <Localized id="restaurant-rcpt-font-size-heading">Font Size</Localized>
      </div>
      <div
        className="resto-segmented-group resto-segmented-group--4"
        role="group"
        aria-label={requiredLocalized(l10n, 'restaurant-rcpt-font-size-heading')}
      >
        <button
          type="button"
          className={`resto-segmented-btn ${fontSize === 'very_small' ? 'resto-segmented-btn--active' : ''}`}
          onClick={() => setFontSize('very_small')}
        >
          <Localized id="restaurant-rcpt-font-size-very-small">Very Small</Localized>
        </button>
        <button
          type="button"
          className={`resto-segmented-btn ${fontSize === 'small' ? 'resto-segmented-btn--active' : ''}`}
          onClick={() => setFontSize('small')}
        >
          <Localized id="restaurant-rcpt-font-size-small">Small</Localized>
        </button>
        <button
          type="button"
          className={`resto-segmented-btn ${fontSize === 'medium' ? 'resto-segmented-btn--active' : ''}`}
          onClick={() => setFontSize('medium')}
        >
          <Localized id="restaurant-rcpt-font-size-medium">Medium</Localized>
        </button>
        <button
          type="button"
          className={`resto-segmented-btn ${fontSize === 'large' ? 'resto-segmented-btn--active' : ''}`}
          onClick={() => setFontSize('large')}
        >
          <Localized id="restaurant-rcpt-font-size-large">Large</Localized>
        </button>
      </div>
    </div>

    {/* Paper Margins (3-30mm top/bottom, 3-15mm left/right) */}
    <div>
      <div className="resto-toggle-title">
        <Localized id="restaurant-margins-heading">Paper Margins (mm)</Localized>
      </div>
      <div className="resto-margins-grid">
        {/* Margin Top (3-30 mm) */}
        <div className="resto-margin-card">
          <div className="resto-margin-header">
            <label htmlFor="resto-margin-top" className="resto-margin-label">
              <Localized id="restaurant-margin-top">Top</Localized>
            </label>
            <span className="resto-margin-range">3 – 30 mm</span>
          </div>
          <div className="resto-margin-input-wrap">
            <input
              id="resto-margin-top"
              type="number"
              className="resto-margin-input"
              min={3}
              max={30}
              value={marginTop}
              onChange={(e) => setMarginTop(clamp(Number(e.target.value), 3, 30))}
            />
            <span className="resto-margin-unit">mm</span>
          </div>
        </div>

        {/* Margin Bottom (3-30 mm) */}
        <div className="resto-margin-card">
          <div className="resto-margin-header">
            <label htmlFor="resto-margin-bottom" className="resto-margin-label">
              <Localized id="restaurant-margin-bottom">Bottom</Localized>
            </label>
            <span className="resto-margin-range">3 – 30 mm</span>
          </div>
          <div className="resto-margin-input-wrap">
            <input
              id="resto-margin-bottom"
              type="number"
              className="resto-margin-input"
              min={3}
              max={30}
              value={marginBottom}
              onChange={(e) => setMarginBottom(clamp(Number(e.target.value), 3, 30))}
            />
            <span className="resto-margin-unit">mm</span>
          </div>
        </div>

        {/* Margin Left (3-15 mm) */}
        <div className="resto-margin-card">
          <div className="resto-margin-header">
            <label htmlFor="resto-margin-left" className="resto-margin-label">
              <Localized id="restaurant-margin-left">Left</Localized>
            </label>
            <span className="resto-margin-range">3 – 15 mm</span>
          </div>
          <div className="resto-margin-input-wrap">
            <input
              id="resto-margin-left"
              type="number"
              className="resto-margin-input"
              min={3}
              max={15}
              value={marginLeft}
              onChange={(e) => setMarginLeft(clamp(Number(e.target.value), 3, 15))}
            />
            <span className="resto-margin-unit">mm</span>
          </div>
        </div>

        {/* Margin Right (3-15 mm) */}
        <div className="resto-margin-card">
          <div className="resto-margin-header">
            <label htmlFor="resto-margin-right" className="resto-margin-label">
              <Localized id="restaurant-margin-right">Right</Localized>
            </label>
            <span className="resto-margin-range">3 – 15 mm</span>
          </div>
          <div className="resto-margin-input-wrap">
            <input
              id="resto-margin-right"
              type="number"
              className="resto-margin-input"
              min={3}
              max={15}
              value={marginRight}
              onChange={(e) => setMarginRight(clamp(Number(e.target.value), 3, 15))}
            />
            <span className="resto-margin-unit">mm</span>
          </div>
        </div>
      </div>
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DisplayOptionsCard({ view }: { view: ReceiptsView }) {
  const { showCurrency, showThousandsSeparator, showDecimals, showTableNumber, showReceiptCode, showDateTime, showStaffName, showItemNotes, setShowCurrency, setShowThousandsSeparator, setShowDecimals, setShowTableNumber, setShowReceiptCode, setShowDateTime, setShowStaffName, setShowItemNotes, l10n, tablesEnabled } = view;
  return (
    <>
  {/* ── Card 2: Display Options ───────────────────────── */}
  <Card
    shadow="sm"
    header={
      <div className="restaurant-settings-card-header">
        <div>
          <h2 className="settings-section-title">
            <Localized id="restaurant-display-options-heading">Display Options</Localized>
          </h2>
          <p>
            <Localized id="restaurant-display-options-sub">Content elements shown on receipt</Localized>
          </p>
        </div>
      </div>
    }
  >
    {/* Toggle: Receipt Code */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-receipt-code">Show Receipt Code</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-receipt-code-desc">
            Print unique hierarchical receipt number
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showReceiptCode}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-receipt-code')}
        className="resto-switch-btn"
        onClick={() => setShowReceiptCode(!showReceiptCode)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {/* Toggle: Date & Time */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-datetime">Show Date &amp; Time</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-datetime-desc">
            Print transaction date and timestamp on header
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showDateTime}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-datetime')}
        className="resto-switch-btn"
        onClick={() => setShowDateTime(!showDateTime)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {/* Toggle: Staff Name */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-staff">Show Staff Name</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-staff-desc">
            Print serving staff or cashier name
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showStaffName}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-staff')}
        className="resto-switch-btn"
        onClick={() => setShowStaffName(!showStaffName)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {/* Toggle: Table Number (only if table management is enabled in resto pos) */}
    {tablesEnabled && (
      <div className="resto-toggle-row">
        <div className="resto-toggle-info">
          <span className="resto-toggle-title">
            <Localized id="workspace-pos-show-table">Show Table Number</Localized>
          </span>
          <span className="resto-toggle-desc">
            <Localized id="restaurant-show-table-desc">
              Print assigned table on receipt header
            </Localized>
          </span>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={showTableNumber}
          aria-label={requiredLocalized(l10n, 'workspace-pos-show-table')}
          className="resto-switch-btn"
          onClick={() => setShowTableNumber(!showTableNumber)}
        >
          <span className="resto-switch-handle" aria-hidden="true" />
        </button>
      </div>
    )}

    {/* Toggle: Menu Order Notes */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-item-notes">Show Menu Order Notes</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-item-notes-desc">
            Print cooking requests and special item notes under menu items
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showItemNotes}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-item-notes')}
        className="resto-switch-btn"
        onClick={() => setShowItemNotes(!showItemNotes)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {/* Toggle: Currency Symbol */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="workspace-pos-show-currency">Show Currency</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-show-currency-desc">
            Prefix prices with currency code or symbol
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showCurrency}
        aria-label={requiredLocalized(l10n, 'workspace-pos-show-currency')}
        className="resto-switch-btn"
        onClick={() => setShowCurrency(!showCurrency)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {/* Toggle: Thousands Separator */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-thousands-sep">Show Thousands Separator</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-thousands-sep-desc">
            Format amounts with thousands separators (e.g. 10.000 vs 10000)
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showThousandsSeparator}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-thousands-sep')}
        className="resto-switch-btn"
        onClick={() => setShowThousandsSeparator(!showThousandsSeparator)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {/* Toggle: Show Decimals */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-decimals">Show Decimals</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-decimals-desc">
            Print cents and fractional units (e.g. ,00)
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showDecimals}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-decimals')}
        className="resto-switch-btn"
        onClick={() => setShowDecimals(!showDecimals)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function FooterNoticeCard({ view }: { view: ReceiptsView }) {
  const { footer, showFooter, setFooter, setShowFooter, l10n, isFreeTier } = view;
  return (
    <>
  {/* ── Card 3: Footer & Notice ───────────────────────── */}
  <Card
    shadow="sm"
    header={
      <div className="restaurant-settings-card-header">
        <div>
          <h2 className="settings-section-title">
            <Localized id="restaurant-footer-heading">Footer &amp; Notice</Localized>
          </h2>
          <p>
            <Localized id="restaurant-footer-sub">Closing notes and plan tier information</Localized>
          </p>
        </div>
      </div>
    }
  >
    {/* Toggle: Footer Note */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="restaurant-toggle-footer">Show Footer Note</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-toggle-footer-desc">
            Print thank-you or promotional message at bottom
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showFooter}
        aria-label={requiredLocalized(l10n, 'restaurant-toggle-footer')}
        className="resto-switch-btn"
        onClick={() => setShowFooter(!showFooter)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {showFooter && (
      <div style={{ marginTop: 'var(--space-2)' }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', marginBottom: '4px' }}>
          <label htmlFor="resto-rcpt-footer" className="resto-toggle-title" style={{ fontSize: 'var(--text-xs)' }}>
            <Localized id="workspace-pos-footer">Receipt Footer Text</Localized>
          </label>
          <span style={{ fontSize: 'var(--text-xs)', color: 'var(--color-fg-muted)' }}>
            {footer.length}/500
          </span>
        </div>
        <textarea
          id="resto-rcpt-footer"
          className="resto-textarea"
          rows={3}
          maxLength={500}
          placeholder={requiredLocalized(l10n, 'restaurant-footer-placeholder')}
          value={footer}
          onChange={(e) => setFooter(e.target.value)}
        />
      </div>
    )}

    {/* Free Tier Watermark Notice */}
    <div className={`resto-tier-notice ${isFreeTier ? 'resto-tier-notice--free' : 'resto-tier-notice--paid'}`}>
      {isFreeTier ? (
        <Localized id="restaurant-free-tier-watermark-notice">
          Free Plan: &ldquo;kasir.mu&rdquo; is always printed after footer
        </Localized>
      ) : (
        <Localized id="restaurant-paid-tier-watermark-notice">
          Paid Plan: Watermark removed
        </Localized>
      )}
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function HeaderBrandingCard({ view }: { view: ReceiptsView }) {
  const { businessLogo, logoPosition, headerTitle, headerLine1, headerLine2, setBusinessLogo, setLogoPosition, setHeaderTitle, setHeaderLine1, setHeaderLine2, l10n, fileInputRef, handleLogoFileChange } = view;
  return (
    <>
  {/* ── Card 4: Header & Branding ───────────────────── */}
  <Card
    shadow="sm"
    header={
      <div className="restaurant-settings-card-header">
        <div>
          <h2 className="settings-section-title">
            <Localized id="restaurant-header-branding-heading">Header &amp; Branding</Localized>
          </h2>
          <p>
            <Localized id="restaurant-header-branding-sub">Logo and store header text</Localized>
          </p>
        </div>
      </div>
    }
  >
    {/* Business Logo Section */}
    <div className="resto-logo-section">
      <div className="resto-toggle-title">
        <Localized id="restaurant-logo-heading">Business Logo</Localized>
      </div>
      <div className="resto-toggle-desc">
        <Localized id="restaurant-logo-desc">
          Upload a square PNG or SVG logo for the receipt header
        </Localized>
      </div>
      <div className="resto-logo-row">
        <div className="resto-logo-thumb-box">
          {businessLogo ? (
            <img
              src={businessLogo}
              alt={l10n.getString('restaurant-logo-preview-alt')}
              className="resto-logo-thumb"
            />
          ) : (
            <span style={{ fontSize: '10px', color: 'var(--color-fg-muted)' }}>
              <Localized id="restaurant-logo-no-logo"><span>No logo</span></Localized>
            </span>
          )}
        </div>
        <div className="resto-logo-actions">
          <input
            type="file"
            ref={fileInputRef}
            accept=".svg,.png,.jpg,.jpeg,.webp"
            style={{ display: 'none' }}
            onChange={handleLogoFileChange}
          />
          <div style={{ display: 'flex', gap: '8px' }}>
            <Button
              variant="secondary"
              size="md"
              className="resto-logo-upload-btn"
              onClick={() => fileInputRef.current?.click()}
            >
              <Localized id="restaurant-logo-upload-btn">Choose Logo</Localized>
            </Button>
            {businessLogo && (
              <Button
                variant="ghost"
                size="md"
                className="resto-logo-remove-btn"
                onClick={() => setBusinessLogo('')}
              >
                <Localized id="restaurant-logo-remove-btn">Remove Logo</Localized>
              </Button>
            )}
          </div>
          <input
            type="text"
            className="resto-text-input"
            // A placeholder is not an accessible name — it vanishes
            // on the first keystroke, and a screen reader may not
            // announce it at all. The same bundle string serves as
            // the label.
            aria-label={l10n.getString('restaurant-logo-url-placeholder')}
            placeholder={requiredLocalized(l10n, 'restaurant-logo-url-placeholder')}
            value={
              businessLogo.startsWith('data:') && !businessLogo.startsWith('data:image/svg+xml;utf8,')
                ? l10n.getString('restaurant-logo-custom-uploaded')
                : businessLogo
            }
            onFocus={(e) => {
              if (businessLogo.startsWith('data:') && !businessLogo.startsWith('data:image/svg+xml;utf8,')) {
                e.target.select();
              }
            }}
            onChange={(e) => {
              const val = e.target.value;
              // The guard must read the SAME localized sentinel the value
              // above renders. A hardcoded 'Custom uploaded' check left the
              // Indonesian label writable as if it were a URL: editing the
              // field stored the translated placeholder as the logo.
              if (val === '' || !val.startsWith(l10n.getString('restaurant-logo-custom-uploaded'))) {
                setBusinessLogo(normalizeLogoInput(val));
              }
            }}
          />
        </div>
      </div>

      {businessLogo && (
        <div style={{ marginTop: 'var(--space-2)' }}>
          <div className="resto-toggle-desc" style={{ marginBottom: '4px', fontWeight: 500 }}>
            <Localized id="restaurant-logo-position-heading">Logo Position</Localized>
          </div>
          <div
            className="resto-segmented-group"
            role="group"
            aria-label={l10n.getString('restaurant-logo-position-heading')}
          >
            <button
              type="button"
              className={`resto-segmented-btn ${logoPosition === 'left' ? 'resto-segmented-btn--active' : ''}`}
              onClick={() => setLogoPosition('left')}
            >
              <Localized id="restaurant-logo-pos-left">Left</Localized>
            </button>
            <button
              type="button"
              className={`resto-segmented-btn ${logoPosition === 'top' ? 'resto-segmented-btn--active' : ''}`}
              onClick={() => setLogoPosition('top')}
            >
              <Localized id="restaurant-logo-pos-top">Top</Localized>
            </button>
            <button
              type="button"
              className={`resto-segmented-btn ${logoPosition === 'right' ? 'resto-segmented-btn--active' : ''}`}
              onClick={() => setLogoPosition('right')}
            >
              <Localized id="restaurant-logo-pos-right">Right</Localized>
            </button>
          </div>
        </div>
      )}
    </div>

    {/* Header Configuration (Title, Line 1, Line 2) */}
    <div>
      <div className="resto-toggle-title" style={{ marginBottom: 'var(--space-2)' }}>
        <Localized id="restaurant-header-config-heading">Receipt Header Details</Localized>
      </div>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 'var(--space-3)' }}>
        <div>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', marginBottom: 'var(--space-1)' }}>
            <label htmlFor="resto-header-title" className="resto-toggle-desc" style={{ fontWeight: 500 }}>
              <Localized id="restaurant-header-title-label">Receipt Title</Localized>
            </label>
            <span style={{ fontSize: '11px', fontFamily: 'var(--font-mono)', color: 'var(--color-fg-muted)' }}>
              {headerTitle.length}/{MAX_HEADER_TITLE_LENGTH}
            </span>
          </div>
          <input
            id="resto-header-title"
            type="text"
            maxLength={MAX_HEADER_TITLE_LENGTH}
            className="resto-text-input"
            placeholder={requiredLocalized(l10n, 'restaurant-header-title-placeholder')}
            value={headerTitle}
            onChange={(e) => setHeaderTitle(e.target.value.slice(0, MAX_HEADER_TITLE_LENGTH))}
          />
        </div>
        <div>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', marginBottom: 'var(--space-1)' }}>
            <label htmlFor="resto-header-line1" className="resto-toggle-desc" style={{ fontWeight: 500 }}>
              <Localized id="restaurant-header-line1-label">Header Line 1</Localized>
            </label>
            <span style={{ fontSize: '11px', fontFamily: 'var(--font-mono)', color: 'var(--color-fg-muted)' }}>
              {headerLine1.length}/{MAX_HEADER_LINE_LENGTH}
            </span>
          </div>
          <input
            id="resto-header-line1"
            type="text"
            maxLength={MAX_HEADER_LINE_LENGTH}
            className="resto-text-input"
            placeholder={requiredLocalized(l10n, 'restaurant-header-line1-placeholder')}
            value={headerLine1}
            onChange={(e) => setHeaderLine1(e.target.value.slice(0, MAX_HEADER_LINE_LENGTH))}
          />
        </div>
        <div>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', marginBottom: 'var(--space-1)' }}>
            <label htmlFor="resto-header-line2" className="resto-toggle-desc" style={{ fontWeight: 500 }}>
              <Localized id="restaurant-header-line2-label">Header Line 2 (Optional)</Localized>
            </label>
            <span style={{ fontSize: '11px', fontFamily: 'var(--font-mono)', color: 'var(--color-fg-muted)' }}>
              {headerLine2.length}/{MAX_HEADER_LINE_LENGTH}
            </span>
          </div>
          <input
            id="resto-header-line2"
            type="text"
            maxLength={MAX_HEADER_LINE_LENGTH}
            className="resto-text-input"
            placeholder={requiredLocalized(l10n, 'restaurant-header-line2-placeholder')}
            value={headerLine2}
            onChange={(e) => setHeaderLine2(e.target.value.slice(0, MAX_HEADER_LINE_LENGTH))}
          />
        </div>
      </div>
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TaxRoundingCard({ view }: { view: ReceiptsView }) {
  const { showTax, taxRoundingMode, taxRatePercent, setTaxRoundingMode, setShowTax, setTaxRatePercent, l10n } = view;
  return (
    <>
  {/* ── Card 5: Taxes & Rounding ──────────────────────── */}
  <Card
    shadow="sm"
    header={
      <div className="restaurant-settings-card-header">
        <div>
          <h2 className="settings-section-title">
            <Localized id="restaurant-tax-heading">Taxes &amp; Rounding</Localized>
          </h2>
          <p>
            <Localized id="restaurant-tax-sub">Tax calculation and rounding rules</Localized>
          </p>
        </div>
      </div>
    }
  >
    {/* Toggle: Tax & Tax Rate Input */}
    <div className="resto-toggle-row">
      <div className="resto-toggle-info">
        <span className="resto-toggle-title">
          <Localized id="workspace-pos-show-tax">Show Tax</Localized>
        </span>
        <span className="resto-toggle-desc">
          <Localized id="restaurant-show-tax-desc">
            Print tax rate and amount breakdown
          </Localized>
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={showTax}
        aria-label={requiredLocalized(l10n, 'workspace-pos-show-tax')}
        className="resto-switch-btn"
        onClick={() => setShowTax(!showTax)}
      >
        <span className="resto-switch-handle" aria-hidden="true" />
      </button>
    </div>

    {showTax && (
      <>
        <div className="resto-tax-input-wrap">
          <label htmlFor="resto-tax-rate" className="resto-toggle-title" style={{ fontSize: 'var(--text-xs)' }}>
            <Localized id="restaurant-tax-rate-label">Tax Rate (%)</Localized>
          </label>
          <input
            id="resto-tax-rate"
            type="number"
            className="resto-margin-input"
            style={{ maxWidth: '80px' }}
            min={0}
            max={100}
            step={0.5}
            value={taxRatePercent}
            onChange={(e) => setTaxRatePercent(clamp(Number(e.target.value), 0, 100))}
          />
          <span style={{ fontSize: 'var(--text-xs)', color: 'var(--color-fg-muted)' }}>
            <Localized id="restaurant-tax-rate-hint">
              Standard restaurant PB1 is 10%, VAT/PPN is 11–12%
            </Localized>
          </span>
        </div>

        {/* Tax Rounding */}
        <div style={{ marginTop: 'var(--space-3)' }}>
          <div className="resto-toggle-title" style={{ marginBottom: '4px' }}>
            <Localized id="workspace-pos-tax-rounding">Tax Rounding</Localized>
          </div>
          <div className="resto-toggle-desc" style={{ marginBottom: '6px' }}>
            <Localized id="restaurant-tax-rounding-desc">
              Rounding method applied to fractional tax amounts
            </Localized>
          </div>
          <div
            className="resto-segmented-group"
            role="group"
            aria-label={requiredLocalized(l10n, 'workspace-pos-tax-rounding')}
          >
            <button
              type="button"
              className={`resto-segmented-btn ${taxRoundingMode === 'half_up' ? 'resto-segmented-btn--active' : ''}`}
              onClick={() => setTaxRoundingMode('half_up')}
            >
              <Localized id="workspace-pos-tax-rounding-halfup">Round Half Up</Localized>
            </button>
            <button
              type="button"
              className={`resto-segmented-btn ${taxRoundingMode === 'truncate' ? 'resto-segmented-btn--active' : ''}`}
              onClick={() => setTaxRoundingMode('truncate')}
            >
              <Localized id="workspace-pos-tax-rounding-truncate">Truncate (Legacy)</Localized>
            </button>
          </div>
        </div>
      </>
    )}
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PrimaryPrinterSection({ view }: { view: ReceiptsView }) {
  const { printerConnection, printerDevicePath, printerPaperSize, l10n, btPermissionsGranted, pairedBtDevices, handlePrinterConnectionChange, handlePrinterDevicePathChange, handlePrinterPaperSizeChange } = view;
  return (
    <>
  {/* Primary Receipt Printer */}
  <div style={{ marginBottom: 'var(--space-3)' }}>
    <label htmlFor="resto-hw-printer-conn" className="resto-toggle-title" style={{ display: 'block', marginBottom: '4px' }}>
      <Localized id="restaurant-printer-connection">Connection</Localized>
    </label>
    <SettingsSelect
      id="resto-hw-printer-conn"
      value={printerConnection}
      onChange={handlePrinterConnectionChange}
      options={[
        { value: 'auto', label: l10n.getString('restaurant-printer-conn-auto') },
        { value: 'bluetooth', label: l10n.getString('restaurant-printer-conn-bluetooth') },
        { value: 'network', label: l10n.getString('restaurant-printer-conn-network') },
        { value: 'usb', label: l10n.getString('restaurant-printer-conn-usb') },
        { value: 'serial', label: l10n.getString('restaurant-printer-conn-serial') },
        { value: 'disabled', label: l10n.getString('restaurant-printer-conn-disabled') },
      ]}
    />
  </div>

  {printerConnection === 'bluetooth' && (
    <div style={{ marginBottom: 'var(--space-3)' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '4px' }}>
        <label htmlFor="resto-hw-printer-path" className="resto-toggle-title">
          {l10n.getString('restaurant-printer-bt-mac-label')}
        </label>
        {btPermissionsGranted === false && (
          <button
            type="button"
            className="restaurant-settings-back-btn"
            style={{ fontSize: 'var(--text-xs)', padding: '2px 8px', border: '1px solid var(--color-primary)' }}
            onClick={() => {
              const win = window as unknown as {
                __kasirmuNative?: { requestBluetoothPermissions?: () => void };
              };
              win.__kasirmuNative?.requestBluetoothPermissions?.();
            }}
          >
            {l10n.getString('restaurant-printer-bt-grant')}
          </button>
        )}
      </div>
      {pairedBtDevices.length > 0 && (
        <div style={{ marginBottom: '6px' }}>
          <select
            className="resto-text-input"
            style={{ marginBottom: '6px' }}
            value={pairedBtDevices.some((d) => d.address === printerDevicePath) ? printerDevicePath : ''}
            onChange={(e) => {
              if (e.target.value) handlePrinterDevicePathChange(e.target.value);
            }}
          >
            <option value="">{l10n.getString('restaurant-printer-bt-paired-placeholder')}</option>
            {pairedBtDevices.map((d) => (
              <option key={d.address} value={d.address}>
                {d.name} ({d.address})
              </option>
            ))}
          </select>
        </div>
      )}
      <input
        id="resto-hw-printer-path"
        type="text"
        className="resto-text-input"
        placeholder={l10n.getString('restaurant-printer-bt-mac-placeholder')}
        value={printerDevicePath}
        onChange={(e) => handlePrinterDevicePathChange(e.target.value)}
      />
    </div>
  )}

  {(printerConnection === 'network' || printerConnection === 'serial' || printerConnection === 'usb') && (
    <div style={{ marginBottom: 'var(--space-3)' }}>
      <label htmlFor="resto-hw-printer-path" className="resto-toggle-title" style={{ display: 'block', marginBottom: '4px' }}>
        {printerConnection === 'network'
          ? l10n.getString('restaurant-printer-ip-label')
          : l10n.getString('restaurant-printer-port-label')}
      </label>
      <input
        id="resto-hw-printer-path"
        type="text"
        className="resto-text-input"
        placeholder={printerConnection === 'network'
          ? l10n.getString('restaurant-printer-ip-placeholder')
          : l10n.getString('restaurant-printer-port-placeholder')}
        value={printerDevicePath}
        onChange={(e) => handlePrinterDevicePathChange(e.target.value)}
      />
    </div>
  )}

  <div style={{ marginBottom: 'var(--space-4)' }}>
    <label htmlFor="resto-hw-printer-paper" className="resto-toggle-title" style={{ display: 'block', marginBottom: '4px' }}>
      <Localized id="restaurant-printer-papersize">Paper Size</Localized>
    </label>
    <SettingsSelect
      id="resto-hw-printer-paper"
      value={printerPaperSize}
      onChange={handlePrinterPaperSizeChange}
      options={[
        { value: '58', label: '58 mm' },
        { value: '80', label: '80 mm' },
      ]}
    />
  </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function KitchenPrinterSection({ view }: { view: ReceiptsView }) {
  const { kitchenConnection, kitchenDevicePath, l10n, hasKdsFeature, testingKitchenChit, handleTestKitchenChit, handleKitchenConnectionChange, handleKitchenDevicePathChange } = view;
  return (
    <>
  {/* Kitchen Printer */}
  <div
    className={!hasKdsFeature ? 'resto-kitchen-printer--disabled' : undefined}
    style={{
      borderTop: '1px solid var(--color-border)',
      paddingTop: 'var(--space-3)',
      ...(!hasKdsFeature ? { opacity: 0.6 } : {}),
    }}
  >
    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '4px' }}>
      <label htmlFor="resto-hw-kitchen-conn" className="resto-toggle-title">
        <Localized id="restaurant-kitchen-printer-conn">Kitchen Printer Connection</Localized>
      </label>
      {!hasKdsFeature && (
        <span className="restaurant-preview-badge" style={{ fontSize: '10px' }}>
          <Localized id="restaurant-kds-plan-required">Pro Plan or KDS Required</Localized>
        </span>
      )}
    </div>
    {!hasKdsFeature && (
      <p style={{ margin: '0 0 var(--space-2) 0', fontSize: 'var(--text-xs)', color: 'var(--color-fg-muted)' }}>
        <Localized id="restaurant-kds-plan-desc">
          Kitchen printer routing requires a subscription plan with Kitchen Display (KDS) enabled.
        </Localized>
      </p>
    )}
    <div style={{ marginBottom: 'var(--space-3)' }}>
      <SettingsSelect
        id="resto-hw-kitchen-conn"
        value={hasKdsFeature ? kitchenConnection : 'disabled'}
        onChange={handleKitchenConnectionChange}
        disabled={!hasKdsFeature}
        options={[
          { value: 'disabled', label: l10n.getString('restaurant-printer-conn-disabled') },
          { value: 'bluetooth', label: l10n.getString('restaurant-printer-conn-bluetooth') },
          { value: 'network', label: l10n.getString('restaurant-printer-conn-network') },
          { value: 'usb', label: l10n.getString('restaurant-printer-conn-usb') },
          { value: 'serial', label: l10n.getString('restaurant-printer-conn-serial') },
        ]}
      />
    </div>

    {hasKdsFeature && kitchenConnection !== 'disabled' && (
      <div>
        <label htmlFor="resto-hw-kitchen-path" className="resto-toggle-title" style={{ display: 'block', marginBottom: '4px' }}>
          {l10n.getString('restaurant-kitchen-printer-path-label')}
        </label>
        <input
          id="resto-hw-kitchen-path"
          type="text"
          className="resto-text-input"
          placeholder={kitchenConnection === 'network'
            ? l10n.getString('restaurant-kitchen-printer-net-placeholder')
            : kitchenConnection === 'bluetooth'
              ? l10n.getString('restaurant-kitchen-printer-bt-placeholder')
              : l10n.getString('restaurant-kitchen-printer-serial-placeholder')}
          value={kitchenDevicePath}
          onChange={(e) => handleKitchenDevicePathChange(e.target.value)}
        />
        <div style={{ marginTop: 'var(--space-3)' }}>
          <Button
            variant="secondary"
            size="sm"
            data-testid="restaurant-kitchen-test-chit-btn"
            state={testingKitchenChit ? 'processing' : 'ready'}
            onClick={handleTestKitchenChit}
          >
            <Localized id="restaurant-test-kitchen-chit">
              <span>Print Test Chit</span>
            </Localized>
          </Button>
        </div>
      </div>
    )}
  </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function HardwarePrintersCard({ view }: { view: ReceiptsView }) {
  return (
    <>
  {/* ── Card 6: Hardware Printers ──────────────────────── */}
  <Card
    shadow="sm"
    header={
      <div className="restaurant-settings-card-header">
        <div>
          <h2 className="settings-section-title">
            <Localized id="restaurant-receipt-printers-heading">Printers</Localized>
          </h2>
          <p>
            <Localized id="restaurant-receipt-source-device">Device profile (this terminal)</Localized>
          </p>
        </div>
      </div>
    }
  >
          <PrimaryPrinterSection view={view} />
          <KitchenPrinterSection view={view} />
        </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export default function RestaurantReceiptsScreen({
  terminalId: propTerminalId,
  onSaved,
  onBack,
  tablesEnabled: propTablesEnabled,
}: RestaurantReceiptsScreenProps) {
  const settingsCtx = useOptionalSettings();
  const settings = settingsCtx?.settings ?? FALLBACK_SETTINGS;
  const markSettingsUpdated = settingsCtx?.markSettingsUpdated;
  // `resolvedStoreId` is read for ONE purpose: the receipt preferences below are keyed by
  // store, so two terminals in one store share them and two stores on one device do not.
  // Round 168 added `utils/scopedStorage.ts` for exactly this; round 169 applied it here.
  const { sessionToken, terminalId: contextTerminalId, resolvedStoreId } = useWorkspace();
  const { caps } = useSubscription();
  const { session } = useAuth();
  const { isEnabled } = useFeatures();
  const effectiveTerminalId = propTerminalId || contextTerminalId || '';
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const hw = useTerminalHardware(effectiveTerminalId, settings.store.currency);

  const tablesEnabled = propTablesEnabled !== undefined ? propTablesEnabled : isEnabled(FEATURES.TABLE_MANAGEMENT);
  const { isFreeTier, hasKdsFeature } = receiptTierFlags(caps);
  const staffDisplayName = session?.display_name || 'Budi S.';

  // ── Receipt format draft state ──────────────────────────────
  const [paperWidth, setPaperWidth] = useState<'standard' | 'narrow'>('standard');
  const [fontSize, setFontSize] = useState<ReceiptFontSize>('medium');
  const [showCurrency, setShowCurrency] = useState(false);
  const [showThousandsSeparator, setShowThousandsSeparator] = useState(false);
  const [showDecimals, setShowDecimals] = useState(false);
  const [showTableNumber, setShowTableNumber] = useState(false);
  const [taxRoundingMode, setTaxRoundingMode] = useState<'half_up' | 'truncate'>('half_up');
  const [footer, setFooter] = useState('');

  // ── New Toggles ─────────────────────────────────────────────
  const [showReceiptCode, setShowReceiptCode] = useState(true);
  const [showDateTime, setShowDateTime] = useState(true);
  const [showStaffName, setShowStaffName] = useState(true);
  const [showFooter, setShowFooter] = useState(true);
  const [showItemNotes, setShowItemNotes] = useState(true);
  const [showTax, setShowTax] = useState(true);
  const [taxRatePercent, setTaxRatePercent] = useState(10);
  const [businessLogo, setBusinessLogo] = useState<string>('');
  const [logoPosition, setLogoPosition] = useState<ReceiptLogoPosition>('left');
  const [headerTitle, setHeaderTitle] = useState('');
  const [headerLine1, setHeaderLine1] = useState('');
  const [headerLine2, setHeaderLine2] = useState('');
  const [previewMode, setPreviewMode] = useState<'customer' | 'kitchen'>('customer');

  // ── Paper margins state (mm) ────────────────────────────────
  const [marginTop, setMarginTop] = useState(5);
  const [marginBottom, setMarginBottom] = useState(8);
  const [marginLeft, setMarginLeft] = useState(3);
  const [marginRight, setMarginRight] = useState(3);

  // ── Printer device draft state ──────────────────────────────
  const [printerConnection, setPrinterConnection] = useState<'auto' | 'network' | 'usb' | 'serial' | 'bluetooth' | 'disabled'>('auto');
  const [printerDevicePath, setPrinterDevicePath] = useState('');
  const [printerPaperSize, setPrinterPaperSize] = useState<'80' | '58'>('80');
  const [kitchenConnection, setKitchenConnection] = useState<'disabled' | 'network' | 'usb' | 'serial' | 'bluetooth' | 'auto'>('disabled');
  const [kitchenDevicePath, setKitchenDevicePath] = useState('');

  // Bluetooth permission and paired device state (Android native bridge)
  const [btPermissionsGranted, setBtPermissionsGranted] = useState<boolean | null>(null);
  const [pairedBtDevices, setPairedBtDevices] = useState<Array<{ name: string; address: string }>>([]);

  const [saving, setSaving] = useState(false);
  const [showUnsavedDialog, setShowUnsavedDialog] = useState(false);
  const [testingPrint, setTestingPrint] = useState(false);
  const [testingDrawer, setTestingDrawer] = useState(false);
  const [testingKitchenChit, setTestingKitchenChit] = useState(false);
  const [testPrintResult, setTestPrintResult] = useState<TestPrintResult | null>(null);

  /**
   * Resolve a test-print result's Fluent key to display text.
   *
   * `formatTestPrintResult` is pure and returns a KEY (not a sentence), so this
   * screen is the single place that renders it — for the status card and every
   * toast. `detail` is only present on the two `-detail` variants, so passing it
   * to the others is harmless but pointless; passing it always keeps the call one
   * shape.
   */
  const testPrintMessage = useCallback(
    (res: { messageId: string; detail?: string }) =>
      res.detail !== undefined
        ? l10n.getString(res.messageId, { detail: res.detail })
        : l10n.getString(res.messageId),
    [l10n],
  );
  const [dirtyVersion, setDirtyVersion] = useState(0);

  // The workspace (primary-location) scope id used for the scoped
  // receipt_formats layout write, resolved on load. Null until resolved; the
  // scoped write is skipped while it is null so the screen degrades to the
  // legacy path rather than writing to the wrong scope.
  const [receiptWorkspaceId, setReceiptWorkspaceId] = useState<string | null>(null);

  const fileInputRef = useRef<HTMLInputElement>(null);

  // Sync Bluetooth state and bonded devices via native Android bridge
  const refreshBluetoothDevices = useCallback(() => {
    const state = readBluetoothState();
    if (!state) return;
    setBtPermissionsGranted(state.granted);
    if (state.devices !== null) setPairedBtDevices(state.devices);
  }, []);

  useEffect(() => {
    if (printerConnection === 'bluetooth' || kitchenConnection === 'bluetooth') {
      refreshBluetoothDevices();
    }
  }, [printerConnection, kitchenConnection, refreshBluetoothDevices]);

  useEffect(() => {
    const handler = (e: Event) => {
      const custom = e as CustomEvent<{ granted: boolean }>;
      setBtPermissionsGranted(custom.detail?.granted ?? false);
      if (custom.detail?.granted) {
        refreshBluetoothDevices();
      }
    };
    window.addEventListener('kasirmu:bluetoothPermissionResult', handler);
    return () => window.removeEventListener('kasirmu:bluetoothPermissionResult', handler);
  }, [refreshBluetoothDevices]);

  // Track originals for dirty state
  const originalsRef = useRef<ReceiptFormValues | null>(null);
  const [loaded, setLoaded] = useState(false);

  // True when the user-preferences read FAILED (F4). The screen seeds its state
  // and `originalsRef` from localStorage/context BEFORE that read resolves, so a
  // rejected read used to leave `dirty` false and the screen looking saved — with
  // Save enabled over values that were never confirmed. Same guard as
  // RestaurantSettingsScreen: no Save, an explicit error, and a retry.
  const [loadFailed, setLoadFailed] = useState(false);
  const [reloadNonce, setReloadNonce] = useState(0);
  const receiptInitializedRef = useRef(false);
  const hwInitializedRef = useRef(false);

  // Initialize receipt settings from workspace context and stored preferences
  useEffect(() => {
    if (receiptInitializedRef.current) return;
    if (settingsCtx?.loading) return;

    const initial = initialReceiptFormValues(settings, hw.profile, resolvedStoreId);
    applyReceiptFormValues(initial, { setPaperWidth, setFontSize, setShowCurrency, setShowThousandsSeparator, setShowDecimals, setShowTableNumber, setTaxRoundingMode, setFooter, setShowReceiptCode, setShowDateTime, setShowStaffName, setShowFooter, setShowItemNotes, setShowTax, setTaxRatePercent, setBusinessLogo, setLogoPosition, setHeaderTitle, setHeaderLine1, setHeaderLine2, setMarginTop, setMarginBottom, setMarginLeft, setMarginRight });
    setPrinterConnection(initial.printerConnection);
    setPrinterDevicePath(initial.printerDevicePath);
    setPrinterPaperSize(initial.printerPaperSize);
    setKitchenConnection(initial.kitchenConnection);
    setKitchenDevicePath(initial.kitchenDevicePath);

    // Seed originals with EXACT matching loaded values
    originalsRef.current = initial;
    receiptInitializedRef.current = true;
    setLoaded(true);

    // Attempt remote user preferences read
    if (sessionToken) {
      getUserPreferencesScoped(sessionToken)
        .then((prefs) => {
          if (originalsRef.current) {
            applyRemoteReceiptPrefs(
              prefs as Record<string, string | undefined>,
              { setPaperWidth, setFontSize, setShowCurrency, setShowThousandsSeparator, setShowDecimals, setShowTableNumber, setTaxRoundingMode, setFooter, setShowReceiptCode, setShowDateTime, setShowStaffName, setShowFooter, setShowItemNotes, setShowTax, setTaxRatePercent, setBusinessLogo, setLogoPosition, setHeaderTitle, setHeaderLine1, setHeaderLine2, setMarginTop, setMarginBottom, setMarginLeft, setMarginRight },
              originalsRef.current,
              resolvedStoreId,
            );
          }
          setLoadFailed(false);
          setDirtyVersion((v) => v + 1);
        })
        .catch(() => {
          // A FAILED preferences read is not an answer. Do NOT leave the screen
          // looking saved over values that were never confirmed (F4) — the
          // operator's next Save would write them over the real ones.
          setLoadFailed(true);
        });
    }
    // `reloadNonce` is the Retry control's re-run trigger. The init guard above
    // is a ref, so Retry must clear it too (see the handler).
  }, [
    settings,
    settings.receipt,
    settings.store.logo,
    settings.store.name,
    settings.store.address,
    settings.store.thousandsSeparator,
    sessionToken,
    hw.profile,
    settingsCtx?.loading,
    reloadNonce,
    resolvedStoreId,
  ]);

  // Overlay the SCOPED receipt format (the same layer the Settings → Business
  // Defaults card owns) on top of the legacy base above, and remember the
  // workspace id so a save writes back to the scope it read from.
  //
  // Why this exists: the legacy `receipt.*` keys this screen historically
  // wrote are a *fallback* for the scoped `receipt_formats` rows. When a
  // manager saved the Business Defaults card, the scoped rows took effect on
  // the printed receipt while this screen kept displaying (and later
  // re-writing) the shadowed legacy values — a silent conflict. Reading the
  // effective format here means the screen shows what actually prints, and
  // the save below writes the same scope, so the two surfaces converge.
  useEffect(() => {
    if (!sessionToken) return;
    let cancelled = false;
    (async () => {
      try {
        const primary = await getPrimaryLocationScoped(sessionToken);
        if (cancelled) return;
        const workspaceId = primary?.id ?? null;
        setReceiptWorkspaceId(workspaceId);
        const eff = await getReceiptFormatScoped(sessionToken, effectiveTerminalId || null, workspaceId);
        if (cancelled) return;
        applyScopedReceiptFormat(eff, { setPaperWidth, setFontSize, setShowCurrency, setShowThousandsSeparator, setShowDecimals, setShowTableNumber, setTaxRoundingMode, setFooter, setShowReceiptCode, setShowDateTime, setShowStaffName, setShowFooter, setShowItemNotes, setShowTax, setTaxRatePercent, setBusinessLogo, setLogoPosition, setHeaderTitle, setHeaderLine1, setHeaderLine2, setMarginTop, setMarginBottom, setMarginLeft, setMarginRight }, originalsRef);
        setDirtyVersion((v) => v + 1);
      } catch {
        // No scoped format (or no permission): the legacy values stand.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [sessionToken, effectiveTerminalId]);

  // Sync hardware settings when profile arrives
  useEffect(() => {
    if (hwInitializedRef.current || !hw.profile) return;
    const p = hw.profile.hardware.printer;
    const kp = hw.profile.hardware.kitchenPrinter;
    const paperSize = p.paperSize === '58' ? '58' : '80';
    setPrinterConnection(p.connection);
    setPrinterDevicePath(p.devicePath ?? '');
    setPrinterPaperSize(paperSize);
    setKitchenConnection(kp.connection);
    setKitchenDevicePath(kp.devicePath ?? '');

    if (originalsRef.current) {
      originalsRef.current.printerConnection = p.connection;
      originalsRef.current.printerDevicePath = p.devicePath ?? '';
      originalsRef.current.printerPaperSize = paperSize;
      originalsRef.current.kitchenConnection = kp.connection;
      originalsRef.current.kitchenDevicePath = kp.devicePath ?? '';
    }
    hwInitializedRef.current = true;
    setDirtyVersion((v) => v + 1);
  }, [hw.profile]);

  const dirty = useMemo(() => {
    void dirtyVersion;
    if (!loaded || !originalsRef.current) return false;
    const current: ReceiptFormValues = {
      paperWidth,
      fontSize,
      showCurrency,
      showThousandsSeparator,
      showDecimals,
      showTax,
      showTableNumber,
      taxRoundingMode,
      footer,
      showReceiptCode,
      showDateTime,
      showStaffName,
      showFooter,
      showItemNotes,
      taxRatePercent,
      businessLogo,
      logoPosition,
      headerTitle,
      headerLine1,
      headerLine2,
      marginTop,
      marginBottom,
      marginLeft,
      marginRight,
      printerConnection,
      printerDevicePath,
      printerPaperSize,
      kitchenConnection,
      kitchenDevicePath,
    };
    const orig = originalsRef.current;
    return (Object.keys(current) as (keyof ReceiptFormValues)[]).some((k) => current[k] !== orig[k]);
  }, [
    loaded,
    dirtyVersion,
    paperWidth,
    fontSize,
    showCurrency,
    showThousandsSeparator,
    showDecimals,
    showTax,
    showTableNumber,
    taxRoundingMode,
    footer,
    showReceiptCode,
    showDateTime,
    showStaffName,
    showFooter,
    showItemNotes,
    taxRatePercent,
    businessLogo,
    logoPosition,
    headerTitle,
    headerLine1,
    headerLine2,
    marginTop,
    marginBottom,
    marginLeft,
    marginRight,
    printerConnection,
    printerDevicePath,
    printerPaperSize,
    kitchenConnection,
    kitchenDevicePath,
  ]);

  const handlePrinterConnectionChange = (v: string) => {
    const conn = v as 'auto' | 'network' | 'usb' | 'serial' | 'bluetooth' | 'disabled';
    setPrinterConnection(conn);
    hw.updatePrinter({ connection: conn });
    if (conn === 'bluetooth') requestBluetoothPermissionIfNeeded();
  };

  const handlePrinterDevicePathChange = (v: string) => {
    setPrinterDevicePath(v);
    hw.updatePrinter({ devicePath: v });
  };

  const handlePrinterPaperSizeChange = (v: string) => {
    const ps = v as '80' | '58';
    setPrinterPaperSize(ps);
    hw.updatePrinter({ paperSize: ps });
  };

  const handleKitchenConnectionChange = (v: string) => {
    const conn = v as 'disabled' | 'network' | 'usb' | 'serial' | 'bluetooth' | 'auto';
    setKitchenConnection(conn);
    hw.updateKitchenPrinter({ connection: conn });
    if (conn === 'bluetooth') requestBluetoothPermissionIfNeeded();
  };

  const handleKitchenDevicePathChange = (v: string) => {
    setKitchenDevicePath(v);
    hw.updateKitchenPrinter({ devicePath: v });
  };

  const handleLogoFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    if (file.size > 2 * 1024 * 1024) {
      addToast({
        message: l10n.getString('restaurant-receipt-logo-too-large'),
        type: 'error',
      });
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        setBusinessLogo(reader.result);
      }
    };
    reader.readAsDataURL(file);
  };

  // ── Test Print ──────────────────────────────────────────────
  const handleTestPrint = useCallback(async () => {
    const report = (code: TestPrintCode, titleKey: string, type: 'error' | 'success', messageOverride?: string) =>
      reportTestPrintResult({ code, titleKey, type, messageOverride, l10n, addToast, testPrintMessage, setTestPrintResult });
    // Pre-flight checks: authentication session, then printer connection.
    if (!sessionToken) {
      report(TEST_PRINT_CODES.ERR_AUTH_REQUIRED, 'restaurant-test-print-error-title', 'error');
      return;
    }
    const preflight = printerPreflightCode(printerConnection, printerDevicePath);
    if (preflight) {
      report(
        preflight,
        'restaurant-test-print-error-title',
        'error',
        printerConnection === 'bluetooth' && preflight === TEST_PRINT_CODES.ERR_MISSING_PORT
          ? l10n.getString('restaurant-test-print-bt-mac-required')
          : undefined,
      );
      return;
    }

    if (dirty) {
      addToast({
        title: l10n.getString('restaurant-test-print-unsaved-title'),
        message: l10n.getString('restaurant-test-print-unsaved-message'),
        type: 'warning',
      });
    }

    setTestingPrint(true);
    setTestPrintResult(null);
    const start = Date.now();
    try {
      const currency = settings.store.currency || 'IDR';
      // ── This sample prices EXCLUSIVE tax; the preview above prices INCLUSIVE ──
      //
      // Deliberately, and not drift. The mode is a configured property of the tax-rate
      // row, not a global setting. In `crates/kasirmu-core/src/db/sales_tests.rs`,
      // `compute_cart_tax_reports_has_exclusive` seeds an EXCLUSIVE rate
      // (`seed_tax_rate(&conn, "VAT 10%", 1000, true, false)`: tax = subtotal * rate/100,
      // added on top) and `compute_tax_inclusive_does_not_inflate_sale_total` seeds an
      // INCLUSIVE one (`"GST 10%", 1000, true, true`: total unchanged, tax extracted for
      // reporting). In `completedSale.ts` the `subtotal` / `tax` / `total` fields of the
      // returned object are read back from the database without deriving them. So these two
      // samples demonstrate the two modes a store
      // ⚠️ Anchored by test-function and expression, not by line: two of the three numbers
      // cited here pointed at unrelated Rust statements, and a line in a 5,500-line test
      // file is the least stable anchor available.
      // can be configured for. The preview's convention lives in `receiptLogic.ts` as
      // `line total * 100/(100 + rate)`.
      //
      // `RestaurantReceiptsScreen.test.tsx` ("priced EXCLUSIVE tax") pins the convention
      // AND that the two line prices sum to the submitted subtotal, so an edit to one
      // without the other fails rather than printing a sample that does not add up.
      //
      // Full reasoning: docs/records/audits/two-samples-two-tax-modes.md.
      const printRes = await printSalesReceipt(sessionToken, testPrintPayload({
        currency, showTax, taxRatePercent, showItemNotes, tablesEnabled, showTableNumber,
      }));

      await waitAtLeast500ms(start);

      if (printRes && printRes.printed === false) {
        report(TEST_PRINT_CODES.ERR_UNCONFIRMED, 'restaurant-test-print-error-title', 'error');
      } else {
        report(TEST_PRINT_CODES.SUCCESS, 'restaurant-test-print-success-title', 'success');
      }
    } catch (err) {
      await waitAtLeast500ms(start);
      const classified = classifyTestPrintError(err);
      reportTestPrintResult({
        code: classified.code, detail: classified.detail,
        titleKey: 'restaurant-test-print-error-title', type: 'error',
        l10n, addToast, testPrintMessage, setTestPrintResult,
      });
    } finally {
      setTestingPrint(false);
    }
  }, [
    sessionToken,
    printerConnection,
    printerDevicePath,
    settings.store.currency,
    showTax,
    taxRatePercent,
    tablesEnabled,
    showTableNumber,
    showItemNotes,
    addToast,
    dirty,
    l10n,
    testPrintMessage,
  ]);

  // ── Test Cash Drawer ─────────────────────────────────────────
  const handleTestDrawer = useCallback(async () => {
    if (!sessionToken) {
      addToast({
        title: l10n.getString('restaurant-drawer-auth-title'),
        message: l10n.getString('restaurant-drawer-auth-message'),
        type: 'error',
      });
      return;
    }

    setTestingDrawer(true);
    try {
      const res = await openCashDrawerScoped(sessionToken);
      if (res && res.opened !== false) {
        addToast({
          title: l10n.getString('restaurant-drawer-sent-title'),
          message: l10n.getString('restaurant-drawer-sent-message'),
          type: 'success',
        });
      } else {
        addToast({
          title: l10n.getString('restaurant-drawer-unconfirmed-title'),
          message: l10n.getString('restaurant-drawer-unconfirmed-message'),
          type: 'warning',
        });
      }
    } catch (err) {
      addToast({
        title: l10n.getString('restaurant-drawer-failed-title'),
        // ERR-05: the drawer-kick failure text is backend hardware detail; render
        // the screen's own localized copy instead of surfacing it verbatim.
        message: l10nErrorMessage(err, l10n, 'receipts-drawer-kick-failed'),
        type: 'error',
      });
    } finally {
      setTestingDrawer(false);
    }
  }, [sessionToken, addToast, l10n]);

  // ── Test Kitchen Chit ────────────────────────────────────────
  const handleTestKitchenChit = useCallback(async () => {
    if (!sessionToken) {
      addToast({
        title: l10n.getString('restaurant-drawer-auth-title'),
        message: l10n.getString('restaurant-drawer-auth-message'),
        type: 'error',
      });
      return;
    }

    const preflight = printerPreflightCode(kitchenConnection, kitchenDevicePath);
    if (preflight) {
      reportTestPrintResult({
        code: preflight,
        titleKey: 'restaurant-test-print-error-title',
        type: 'error',
        messageOverride: kitchenConnection === 'bluetooth' && preflight === TEST_PRINT_CODES.ERR_MISSING_PORT
          ? l10n.getString('restaurant-test-print-bt-mac-required')
          : undefined,
        l10n, addToast, testPrintMessage,
      });
      return;
    }

    setTestingKitchenChit(true);
    const start = Date.now();
    try {
      const res = await printKdsChitScoped(sessionToken, 'test-order-chit');
      await waitAtLeast500ms(start);
      if (res !== false) {
        addToast({
          title: l10n.getString('restaurant-test-kitchen-chit-success-title'),
          message: l10n.getString('restaurant-test-kitchen-chit-success'),
          type: 'success',
        });
      } else {
        reportTestPrintResult({
          code: TEST_PRINT_CODES.ERR_UNCONFIRMED,
          titleKey: 'restaurant-test-print-error-title',
          type: 'warning',
          l10n, addToast, testPrintMessage,
        });
      }
    } catch (err) {
      await waitAtLeast500ms(start);
      const classified = classifyTestPrintError(err);
      reportTestPrintResult({
        code: classified.code, detail: classified.detail,
        titleKey: 'restaurant-test-print-error-title', type: 'error',
        l10n, addToast, testPrintMessage,
      });
    } finally {
      setTestingKitchenChit(false);
    }
  }, [sessionToken, kitchenConnection, kitchenDevicePath, addToast, l10n, testPrintMessage]);

  // ── Save handler ────────────────────────────────────────────
  const handleSave = useCallback(async () => {
    // Same guard the other token-dependent callbacks in this file already carry: the
    // `if (!sessionToken) return;` opening `handleTestPrint`, `handleTestDrawer` and
    // `handleTestKitchenChit`, and the one in the load effect. This one pushed its FIRST
    // task with `sessionToken ?? ''` and only guarded the later ones with
    // `if (sessionToken && …)`, so an empty token fired a bogus
    // `set_receipt_settings_scoped('')` before the guarded tasks skipped.
    //
    // ⚠️ Anchored by callback NAME, and the set is now stated correctly. The previous
    // wording claimed FIVE others and listed five line numbers; measured 2026-10-19, two of
    // those numbers landed on a dependency-array tail and a `finally` block, and one named
    // a callback that never reads `sessionToken` at all (`refreshBluetoothDevices` — its
    // primary-location work is guarded in the load effect instead). A line-check passed all
    // five. The list above is what the file actually contains.
    //
    // Not reachable through the UI today — the mock always supplies a token, and the Save
    // button is disabled until an edit makes the screen dirty — so this is a consistency fix
    // rather than a defect repair. Against the real backend an empty token is rejected, and a
    // rejected task inside the `Promise.all` would surface as a failed save for a form the
    // operator never got to submit. The Save button also gains the token in its gate below.
    if (!sessionToken) return;
    setSaving(true);
    const start = Date.now();
    try {
      const values: ReceiptFormValues = {
        paperWidth, fontSize, showCurrency, showThousandsSeparator, showDecimals,
        showTax, showTableNumber, taxRoundingMode, footer, showReceiptCode,
        showDateTime, showStaffName, showFooter, showItemNotes, taxRatePercent,
        businessLogo, logoPosition, headerTitle, headerLine1, headerLine2,
        marginTop, marginBottom, marginLeft, marginRight, printerConnection,
        printerDevicePath, printerPaperSize, kitchenConnection, kitchenDevicePath,
      };
      const tasks = buildReceiptSaveTasks({
        sessionToken,
        values,
        decimalSeparator: settings.receipt.decimalSeparator,
        currency: settings.store.currency,
        tablesEnabled,
        receiptWorkspaceId,
        effectiveTerminalId,
        hw,
      });

      await Promise.all(tasks);

      // Cache to localStorage for instantaneous client load — AFTER the writes
      // resolve, not before (F5, the same defect fixed in
      // RestaurantSettingsScreen). Writing the cache first meant a REJECTED save
      // left localStorage holding the new values while the DB still held the old
      // ones, so the next mount would render the un-persisted edit as if it had
      // been saved. Doing it after the await keeps the cache consistent with what
      // actually committed.
      cacheReceiptPrefs(values, resolvedStoreId);

      originalsRef.current = values;
      setDirtyVersion((v) => v + 1);

      markSettingsUpdated?.([
        'receipt.paperWidth',
        'receipt.showCurrency',
        'receipt.showTax',
        'receipt.showTableNumber',
        'receipt.taxRoundingMode',
        'receipt.footer',
        'receipt.marginTop',
        'receipt.marginBottom',
        'receipt.marginLeft',
        'receipt.marginRight',
      ]);

      await waitAtLeast500ms(start);

      addToast({
        message: l10n.getString('restaurant-save-success'),
        type: 'success',
      });

      onSaved?.();
    } catch {
      await waitAtLeast500ms(start);
      addToast({
        message: l10n.getString('settings-save-error'),
        type: 'error',
      });
    } finally {
      setSaving(false);
    }
  }, [
    sessionToken,
    resolvedStoreId,
    effectiveTerminalId,
    receiptWorkspaceId,
    hw,
    showCurrency,
    showThousandsSeparator,
    settings.store.currency,
    showDecimals,
    settings.receipt.decimalSeparator,
    showTax,
    showFooter,
    footer,
    paperWidth,
    fontSize,
    tablesEnabled,
    showTableNumber,
    showReceiptCode,
    showDateTime,
    showStaffName,
    showItemNotes,
    taxRatePercent,
    businessLogo,
    logoPosition,
    headerTitle,
    headerLine1,
    headerLine2,
    marginTop,
    marginBottom,
    marginLeft,
    marginRight,
    taxRoundingMode,
    printerConnection,
    printerDevicePath,
    printerPaperSize,
    kitchenConnection,
    kitchenDevicePath,
    markSettingsUpdated,
    addToast,
    l10n,
    onSaved,
  ]);


  // ── Back navigation guard ────────────────────────────────────
  // If there are unsaved changes, intercept back/Escape and show the
  // three-button confirmation dialog instead of navigating immediately.
  const handleRequestBack = useCallback(() => {
    if (dirty) {
      setShowUnsavedDialog(true);
    } else {
      onBack?.();
    }
  }, [dirty, onBack]);

  // Trap Escape key so it routes through the same guard.
  useEffect(() => {
    if (!onBack) return; // only active when a back destination exists
    const handler = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      // Don't intercept if a modal/dropdown is already open and handling it.
      // An Element, not a cast: a keydown dispatched on `document` (or any non-Element
      // target) has no closest(), and the unguarded call threw inside the listener.
      const target = e.target;
      if (target instanceof Element && target.closest('[role="dialog"]')) return;
      e.preventDefault();
      e.stopPropagation();
      handleRequestBack();
    };
    document.addEventListener('keydown', handler);
    return () => document.removeEventListener('keydown', handler);
  }, [onBack, handleRequestBack]);

  // ── Accurate Calculations for Thermal Preview ───────────────
  // These values are computed by the pure `receiptLogic` module (unit-tested);
  // the JSX below reads the same names as before the extraction.
  const rollWidthMm = paperRollWidth(paperWidth);
  const printableAreaMm = areaMm(rollWidthMm, marginLeft, marginRight);
  const approxCols = useMemo(
    () => colsFor(paperWidth, printableAreaMm, fontSize),
    [paperWidth, printableAreaMm, fontSize],
  );

  const effectiveDecimalSeparator = decimalSeparatorFor(settings.store.currency, settings.receipt.decimalSeparator);

  const formatPrice = (amount: number) =>
    _formatPrice(
      amount,
      showCurrency,
      settings.store.currency,
      effectiveDecimalSeparator,
      showDecimals ? 2 : 0,
      showThousandsSeparator,
    );

  // Sample gross UNIT prices: Nasi Goreng (35.000), Es Teh Manis (16.000), Ayam Bakar
  // (42.000), with quantities 1 / 2 / 1. When showTax is true, each row shows its LINE
  // TOTAL net of tax — unit * 100/(100 + taxRatePercent) * qty — which is the same
  // convention the real receipt uses (`completedSale.ts:265`, `:644`). Rounded for
  // display (2x Es Teh: 16.000 * 100/110 * 2 = 29.090.90... -> shown as 29.091), while
  // the exact fractional parts are preserved in the subtotal and raw tax inside
  // computeReceiptPreview.
  const preview = computeReceiptPreview({ taxRatePercent, showTax, taxRoundingMode });
  const [sampleItem1Price, sampleItem2Price, sampleItem3Price] = preview.itemPrices;
  const sampleSubtotal = preview.subtotal;
  const sampleTax = preview.tax;
  const sampleTotal = preview.total;
  const sampleCash = preview.cash;
  const sampleChange = preview.change;

  const view: ReceiptsView = { paperWidth, fontSize, showCurrency, showThousandsSeparator, showDecimals, showTax, showTableNumber, taxRoundingMode, footer, showReceiptCode, showDateTime, showStaffName, showFooter, showItemNotes, taxRatePercent, businessLogo, logoPosition, headerTitle, headerLine1, headerLine2, marginTop, marginBottom, marginLeft, marginRight, printerConnection, printerDevicePath, printerPaperSize, kitchenConnection, kitchenDevicePath, setPaperWidth, setFontSize, setShowCurrency, setShowThousandsSeparator, setShowDecimals, setShowTableNumber, setTaxRoundingMode, setFooter, setShowReceiptCode, setShowDateTime, setShowStaffName, setShowFooter, setShowItemNotes, setShowTax, setTaxRatePercent, setBusinessLogo, setLogoPosition, setHeaderTitle, setHeaderLine1, setHeaderLine2, setMarginTop, setMarginBottom, setMarginLeft, setMarginRight, l10n, onBack, handleRequestBack, loadFailed, hw, receiptInitializedRef, hwInitializedRef, setReloadNonce, dirty, saving, handleSave, sessionToken, previewMode, setPreviewMode, tablesEnabled, staffDisplayName, isFreeTier, hasKdsFeature, settings, formatPrice, sampleItem1Price, sampleItem2Price, sampleItem3Price, sampleSubtotal, sampleTax, sampleTotal, sampleCash, sampleChange, approxCols, printableAreaMm, rollWidthMm, testingPrint, handleTestPrint, testingKitchenChit, handleTestKitchenChit, testingDrawer, handleTestDrawer, testPrintResult, testPrintMessage, fileInputRef, handleLogoFileChange, btPermissionsGranted, pairedBtDevices, refreshBluetoothDevices, handlePrinterConnectionChange, handlePrinterDevicePathChange, handlePrinterPaperSizeChange, handleKitchenConnectionChange, handleKitchenDevicePathChange };

  return (
    <div className="restaurant-settings-screen">
      <ReceiptsHeader view={view} />
      <div className="restaurant-settings-main">
      <div className="restaurant-settings-layout">
        <ReceiptPreviewColumn view={view} />
        <main className="restaurant-settings-column">
          <div className="restaurant-settings-grid">
            <div className="restaurant-settings-grid-col">
              <PaperLayoutCard view={view} />
              <DisplayOptionsCard view={view} />
              <FooterNoticeCard view={view} />
            </div>
            <div className="restaurant-settings-grid-col">
              <HeaderBrandingCard view={view} />
              <TaxRoundingCard view={view} />
              <HardwarePrintersCard view={view} />
            </div>
          </div>
        </main>
      </div>
      </div>
  {/* Unsaved-changes guard dialog — shown when back/Escape is triggered with a dirty form */}
  <UnsavedChangesDialog
    open={showUnsavedDialog}
    onCancel={() => setShowUnsavedDialog(false)}
    onDiscard={() => {
      setShowUnsavedDialog(false);
      onBack?.();
    }}
    onSave={async () => {
      await handleSave();
      setShowUnsavedDialog(false);
    }}
    saving={saving}
  />
    </div>
  );
}
