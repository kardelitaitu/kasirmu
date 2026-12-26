/**
 * dataManagementModel — the pure data behind the Data management screen: the
 * DataType union, the DATA_TYPES checklist table, and the three wizard states
 * with their initial values.
 *
 * Moved verbatim out of `features/settings/DataManagementScreen.tsx` by DataManagement
 * lane slice 1: the DataType union, the DATA_TYPES table, the three wizard-state
 * interfaces and their initial values. Nothing here renders, imports React, calls the api
 * layer or reads a Fluent bundle, so the screen's data rules can be tested without
 * mounting it — the shape of kds/kdsSettingsModel.ts.
 *
 * The icon helpers did NOT come along: `eyeIcon`/`eyeOffIcon` and
 * `ICON_PROPS`/`tabIcon`/`folderIcon`/`checkIcon` return JSX, and JSX cannot live in a
 * .ts file. They need a .tsx sibling, which is outside this slice.
 *
 * ⚠️ This paragraph listed six line RANGES for what moved. Every one of them is now past
 * EOF — the source file was reduced to a 38-line composition shell and its body lives in
 * the differently-pathed `features/settings/DataManagementScreen.tsx` — so the ranges
 * pointed at nothing at all while reading as precise. Names survive a move; numbers into a
 * file that can be re-sliced do not.
 *
 * SUPERSEDED paragraph, kept honest: when this table moved (slice 1) it held 12
 * English literals rendered raw by the screen, and measurement said the parity gate
 * had nothing to see — true, because nothing here named a key. A later pass found
 * WHY that was odd: all 12 keys already exist, reviewed and translated in BOTH
 * bundles (settings.ftl :583-594, settings.id.ftl :487-498 — Produk, Kategori,
 * Penjualan, Pelanggan, Pengguna, Pengaturan plus six Indonesian descriptions), and
 * dynamicFluentFamilies.test.ts already enumerates the family as if the screen
 * resolved it. So the code was ignoring shipped copy. The table now carries
 * labelId/descriptionId and NO display text: the .ftl files are the only source for
 * these strings, there is no labelFallback left to drift out of sync with them, and
 * no English was duplicated or invented — the id side needed no edits at all.
 */
export type DataType =
  | 'products'
  | 'categories'
  | 'sales'
  | 'customers'
  | 'users'
  | 'settings';

export const DATA_TYPES: { key: DataType; labelId: string; descriptionId: string }[] = [
  { key: 'products', labelId: 'data-mgmt-type-products', descriptionId: 'data-mgmt-type-products-desc' },
  { key: 'categories', labelId: 'data-mgmt-type-categories', descriptionId: 'data-mgmt-type-categories-desc' },
  { key: 'sales', labelId: 'data-mgmt-type-sales', descriptionId: 'data-mgmt-type-sales-desc' },
  { key: 'customers', labelId: 'data-mgmt-type-customers', descriptionId: 'data-mgmt-type-customers-desc' },
  { key: 'users', labelId: 'data-mgmt-type-users', descriptionId: 'data-mgmt-type-users-desc' },
  { key: 'settings', labelId: 'data-mgmt-type-settings', descriptionId: 'data-mgmt-type-settings-desc' },
];

export interface ExportState {
  selectedTypes: Set<DataType>;
  dateFrom: string;
  dateTo: string;
  password: string;
  passwordConfirm: string;
  step: 'select' | 'encrypt' | 'exporting' | 'done';
  progress: number;
  outputFile: string | null;
  error: string | null;
}

/**
 * The previewed package's header, as `import_preview` reported it.
 *
 * `headerAuthenticated` is the bridge's `header_authenticated`
 * (crates/kasirmu-bridge/src/data/dto.rs:109). It is `false` for a v1
 * `.kasirpkg`: the header was never signed, so the store name, app version,
 * creation time and data types below may have been rewritten before the
 * preview opened the file — and nothing in the package can tell. The screen
 * renders that as a warning, never as a block; a v1 file is still importable.
 */
export interface ImportMetadata {
  name: string;
  version: string;
  types: string[];
  created: string;
  headerAuthenticated: boolean;
}

export interface ImportState {
  selectedFile: string | null;
  metadata: ImportMetadata | null;
  password: string;
  step: 'select' | 'analysing' | 'preview' | 'importing' | 'done';
  analysing: boolean;
  progress: number;
  error: string | null;
  /**
   * Rows the package says it carries, summed across its arms, from `import_preview`.
   *
   * Replaced a `{ added, updated, skipped }` triple whose `updated` and `skipped`
   * halves were hardcoded ZERO: no command reports an update count, and the row
   * count a preview returns is just what the package carries — it cannot know
   * which of those rows this store already has. Two of the three numbers were
   * invented, and the screen printed them as facts.
   */
  packageRows: number | null;
  /**
   * What `import_data` actually reported: rows it wrote, and the sales it left
   * untouched. `null` until the command answers — never a guess.
   */
  imported: { written: number; salesSkipped: number } | null;
}

export interface BackupInfo {
  /**
   * THREE states, and the third is the one that was missing:
   *   string    -> the read answered with a timestamp
   *   null      -> the read ANSWERED that no backup exists; 'Never' is true here
   *   undefined -> the read never answered; it FAILED. Not assertable as 'Never'.
   * null and undefined used to be one value, so a failed read rendered the same compliance
   * claim as an answered-empty one. The string|null|undefined shape is this struct's own
   * existing convention -- lastBackupSize one line below already uses it.
   */
  lastBackup: string | null | undefined;
  lastBackupSize: string | null | undefined;
  backingUp: boolean;
}

// ── Initial state ──────────────────────────────────────────────────

export const INITIAL_EXPORT: ExportState = {
  selectedTypes: new Set(DATA_TYPES.map((t) => t.key)),
  dateFrom: '',
  dateTo: '',
  password: '',
  passwordConfirm: '',
  step: 'select',
  progress: 0,
  outputFile: null,
  error: null,
};

export const INITIAL_IMPORT: ImportState = {
  selectedFile: null,
  metadata: null,
  password: '',
  step: 'select',
  analysing: false,
  progress: 0,
  error: null,
  packageRows: null,
  imported: null,
};
