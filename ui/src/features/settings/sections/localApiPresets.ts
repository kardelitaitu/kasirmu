// ── Local API access presets (ADR-87 D9) ───────────────────────────
//
// The verbatim permission sets behind the preset names the backend
// accepts for API keys and scoped tokens. The UI mirrors them for two
// jobs only: describing each preset in plain language before the
// operator picks it, and recognising a key whose granted set is
// exactly a preset so the list can name it instead of dumping raw
// permission keys. The backend stays authoritative — creation sends
// the preset NAME, never this list.

export interface LocalApiPreset {
  /** Preset name the backend accepts (PRESET_NAMES entry). */
  name: string;
  /** Fluent id of the short label. */
  labelId: string;
  /** Fluent id of the plain-language description. */
  descriptionId: string;
  /** Verbatim granted permission keys. */
  permissions: readonly string[];
}

export const LOCAL_API_PRESETS: readonly LocalApiPreset[] = [
  {
    name: 'accounting',
    labelId: 'settings-local-api-preset-accounting',
    descriptionId: 'settings-local-api-preset-accounting-desc',
    permissions: ['sales:view', 'inventory:view', 'reports:view'],
  },
  {
    name: 'inventory-sync',
    labelId: 'settings-local-api-preset-inventory-sync',
    descriptionId: 'settings-local-api-preset-inventory-sync-desc',
    permissions: ['products:read', 'inventory:view', 'inventory:adjust'],
  },
  {
    name: 'catalog-sync',
    labelId: 'settings-local-api-preset-catalog-sync',
    descriptionId: 'settings-local-api-preset-catalog-sync-desc',
    permissions: [
      'products:read',
      'products:create',
      'categories:read',
      'reference:read',
      'products:upload_images',
    ],
  },
  {
    name: 'ecommerce-sync',
    labelId: 'settings-local-api-preset-ecommerce-sync',
    descriptionId: 'settings-local-api-preset-ecommerce-sync-desc',
    permissions: [
      'products:read',
      'inventory:view',
      'inventory:adjust',
      'products:create',
      'sales:status_update',
    ],
  },
  {
    name: 'dashboard',
    labelId: 'settings-local-api-preset-dashboard',
    descriptionId: 'settings-local-api-preset-dashboard-desc',
    permissions: ['products:read', 'inventory:view', 'reports:view', 'analytics:view'],
  },
  {
    name: 'audit',
    labelId: 'settings-local-api-preset-audit',
    descriptionId: 'settings-local-api-preset-audit-desc',
    permissions: ['audit:view', 'reports:view'],
  },
  {
    name: 'terminal',
    labelId: 'settings-local-api-preset-terminal',
    descriptionId: 'settings-local-api-preset-terminal-desc',
    permissions: [
      'products:read',
      'categories:read',
      'reference:read',
      'plan:read',
      'products:upload_images',
    ],
  },
];

/** Look a preset up by the name the backend accepts. */
export function localApiPresetByName(name: string): LocalApiPreset | undefined {
  return LOCAL_API_PRESETS.find((p) => p.name === name);
}

/**
 * The preset whose granted set is exactly `permissions` (order-free),
 * or undefined for a custom set. Exactness matters: a superset of a
 * preset must not be labelled as that preset, or the list would
 * understate what the key can do.
 */
export function localApiPresetForPermissions(
  permissions: readonly string[],
): LocalApiPreset | undefined {
  const granted = new Set(permissions);
  if (granted.size !== permissions.length) return undefined;
  return LOCAL_API_PRESETS.find(
    (p) => p.permissions.length === granted.size && p.permissions.every((k) => granted.has(k)),
  );
}
