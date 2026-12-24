/**
 * Menu Registry — modules register navigation items here so the
 * AppLayout sidebar can render them dynamically.
 *
 * @example
 * ```tsx
 * import { registerNavItem } from '@/registries/menu-registry';
 *
 * registerNavItem({
 *   route: 'products',
 *   label: 'Products',
 *   feature: 'simple-retail',
 *   icon: <ProductIcon />,
 * });
 * ```
 */

import type { ReactNode } from 'react';
import { passesGate, type RequiredRole } from '@/registries/page-registry';
import { getShellKind, type ShellKind } from '@/utils/shellKind';

// ── Section names ────────────────────────────────────────────────────

/** Sidebar section identifiers for grouping navigation items. */
export type SectionName =
  | 'operations'
  | 'sales'
  | 'products'
  | 'finance'
  | 'customers'
  | 'reports'
  | 'inventory'
  | 'tools'
  | 'settings'
  | 'dev';

/** Maps each section name to its Fluent i18n label key. */
export const SECTION_LABELS: Record<SectionName, string> = {
  operations: 'nav-section-operations',
  sales: 'nav-section-sales',
  products: 'nav-section-products',
  finance: 'nav-section-finance',
  customers: 'nav-section-customers',
  reports: 'nav-section-reports',
  inventory: 'nav-section-inventory',
  tools: 'nav-section-tools',
  settings: 'nav-section-settings',
  dev: 'nav-section-dev',
};

// ── Types ──────────────────────────────────────────────────────────

/** A navigation item registered for the sidebar menu. */
export interface NavItemRegistration {
  /** Route name this nav item navigates to. */
  route: string;
  /** Human-readable label displayed in the sidebar. */
  label: string;
  /** FTL i18n key for the label. Falls back to `label` when not found. */
  i18nKey?: string;
  /** Optional SVG icon element. */
  icon?: ReactNode;
  /** Optional feature key that must be enabled for this item to appear. */
  feature?: string;
  /** Optional role required to see this nav item. 'manager' includes owner. */
  requiredRole?: RequiredRole;
  /**
   * Optional permission key required (0046 registry, e.g. `analytics:view`).
   * Authoritative when the session carries granted keys; falls back to
   * `requiredRole` without them. See `passesGate`.
   */
  requiredPermission?: string;
  /** Section this nav item belongs to for sidebar grouping. */
  section?: SectionName;
  /**
   * Shells whose sidebar should offer this route. Omitted = every shell.
   *
   * A screen may WITHDRAW on one shell (its component returns a notice);
   * the nav item then has to withdraw with it, or the sidebar advertises a
   * destination that opens a notice. Round 101 removed the in-screen doors
   * to Vendor Bills and Topology on the tablet but both kept a nav item —
   * this field is the capability that closes that hole.
   */
  shells?: ShellKind[];
}

// ── Registry ───────────────────────────────────────────────────────

const navItems: NavItemRegistration[] = [];

/**
 * Register a navigation item. Items are displayed in registration order.
 */
export function registerNavItem(item: NavItemRegistration): void {
  navItems.push(item);
}

/**
 * Get all registered nav items (in registration order), optionally
 * filtered by enabled features and user role.
 * Role gating is fail-closed: an omitted `userRole` DENIES role-gated
 * items (a gate with a required role is not satisfied by an unknown
 * user).
 */
export function getNavItems(
  enabledFeatures?: Set<string>,
  userRole?: string,
  permissions?: string[],
): NavItemRegistration[] {
  const shell = getShellKind();
  return navItems.filter((item) => {
    if (item.shells && !item.shells.includes(shell)) {
      return false;
    }
    if (item.feature && enabledFeatures && !enabledFeatures.has(item.feature)) {
      return false;
    }
    return passesGate(item.requiredRole, item.requiredPermission, userRole, permissions);
  });
}

/**
 * Clear all registrations (useful for testing).
 */
export function clearNavItems(): void {
  navItems.length = 0;
}
