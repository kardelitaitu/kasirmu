import { useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components';
import { formatMoney } from '@/types/domain';
import type { StoreSettingsDto } from '@/api/settings';
import type { ShiftDto } from '@/api/shifts';

interface RetailHeaderProps {
  /** Display variant: 'full' (default) shows store info + shift + cashier + clock; 'minimal' shows title + back button. */
  variant?: 'full' | 'minimal';

  // ── Full-variant props ──────────────
  storeSettings?: StoreSettingsDto;
  shiftLoading?: boolean;
  /** The active-shift read THREW — distinct from "read fine, no shift open". */
  shiftLoadFailed?: boolean;
  activeShift?: ShiftDto | null;
  displayName?: string;
  dateStr?: string;
  timeStr?: string;
  shiftDuration?: string | null;
  onWorkspacePicker?: () => void;
  /** Whether the left sidebar panel is open (drives the toggle's aria-expanded state). */
  sidebarOpen?: boolean;
  /** Toggles the left sidebar. When absent, no sidebar toggle button is rendered. */
  onToggleSidebar?: () => void;
  /** Ref to the toggle button so the sidebar can restore focus on close. */
  sidebarToggleRef?: React.RefObject<HTMLButtonElement>;

  // ── Minimal-variant props ────────────
  /** Title displayed in place of the store name when variant is 'minimal'. */
  title?: string;
  /** Back button handler. When provided (and variant is 'minimal'), renders a back button. */
  onBack?: () => void;
  /** Skip-to-content target ID. When provided, renders a visually-hidden skip link before the header (keyboard-accessible on focus). */
  skipTarget?: string;
}

/** Retail POS header — full variant with store info/shift/cashier/clock, or minimal variant with title + back button for sub-views. */
export default function RetailHeader({
  variant = 'full',
  storeSettings,
  shiftLoading,
  shiftLoadFailed,
  activeShift,
  displayName,
  dateStr,
  timeStr,
  shiftDuration,
  onWorkspacePicker,
  sidebarOpen = false,
  onToggleSidebar,
  sidebarToggleRef,
  title,
  onBack,
  skipTarget,
}: RetailHeaderProps) {
  const { l10n } = useLocalization();

  if (variant === 'minimal') {
    return (
      <>
        {skipTarget && (
          <a href={`#${skipTarget}`} className="retail-skip-link">
            {requiredLocalized(l10n, 'retail-skip-to-main')}
          </a>
        )}
        <header className="retail-header retail-header--minimal">
          <div className="retail-header-left">
            {onBack && (
              <button
                type="button"
                className="retail-header-back"
                onClick={onBack}
                aria-label={requiredLocalized(l10n, 'back')}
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
                  <path d="m12 19-7-7 7-7" />
                  <path d="M19 12H5" />
                </svg>
              </button>
            )}
            <div className="retail-header-store">
              {/* The page title. This sub-view IS the whole screen, and the title was
                  a <span> -- so a screen reader arriving here had no heading root at
                  all. Same element and class, now a heading. */}
              <h1 className="retail-header-name">{title}</h1>
            </div>
          </div>
        </header>
      </>
    );
  }

  return (
    <header className="retail-header">
      <div className="retail-header-left">
        {onToggleSidebar && (
          <button
            type="button"
            className={`retail-sidebar-toggle${sidebarOpen ? ' retail-sidebar-toggle--active' : ''}`}
            ref={sidebarToggleRef}
            onClick={onToggleSidebar}
            aria-label={l10n.getString('restaurant-sidebar-toggle-aria')}
            title={l10n.getString('restaurant-sidebar-toggle-aria')}
            aria-expanded={sidebarOpen}
            aria-controls="retail-sidebar-panel"
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="20" height="20" aria-hidden="true">
              <rect width="18" height="18" x="3" y="3" rx="4" />
              <line x1="9" y1="3" x2="9" y2="21" />
            </svg>
          </button>
        )}
        <div className="retail-header-store">
        {storeSettings?.logo && (
          <img
            src={`data:image/png;base64,${storeSettings.logo}`}
            alt={storeSettings.name || requiredLocalized(l10n, 'retail-store-logo-alt')}
            className="retail-header-logo"
          />
        )}
        <div className="retail-header-store-text">
          {/* The page title, for the same reason as the minimal variant above. The
              retail POS is a full-screen workspace with no other heading, and the
              store name is what names the page. */}
          <h1 className="retail-header-name">{storeSettings?.name || l10n.getString('retail-store-name-fallback')}</h1>
          {(storeSettings?.branch || storeSettings?.address) && (
            <div className="retail-header-meta">
              {storeSettings.branch && (
                <span className="retail-header-branch">{storeSettings.branch}</span>
              )}
              {storeSettings.branch && storeSettings.address && (
                <span className="retail-header-meta-sep" aria-hidden="true">&middot;</span>
              )}
              {storeSettings.address && (
                <span className="retail-header-address">{storeSettings.address}</span>
              )}
            </div>
          )}
        </div>
      </div>
      </div>
      <div className="retail-header-right">
        {shiftLoading ? (
          <span className="retail-shift-badge retail-shift-badge--idle">{l10n.getString('loading')}</span>
        ) : shiftLoadFailed ? (
          <span className="retail-shift-badge retail-shift-badge--idle">
            <span className="retail-shift-dot" aria-hidden="true" />
            {l10n.getString('retail-shift-unknown')}
          </span>
        ) : activeShift ? (
          <span className="retail-shift-badge retail-shift-badge--active">
            <span className="retail-shift-dot" aria-hidden="true" />
            {l10n.getString('retail-shift-label')} &middot; {formatMoney({ minor_units: activeShift.totalSalesMinor, currency: storeSettings?.currency ?? 'IDR' })}
          </span>
        ) : (
          <span className="retail-shift-badge retail-shift-badge--idle">
            <span className="retail-shift-dot" aria-hidden="true" />
            {l10n.getString('retail-no-shift')}
          </span>
        )}
        {onWorkspacePicker && (
          <button
            type="button"
            className="retail-header-nav-btn"
            onClick={onWorkspacePicker}
            title={requiredLocalized(l10n, 'retail-header-workspaces-title')}
            aria-label={requiredLocalized(l10n, 'retail-header-workspaces-aria')}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <rect x="3" y="3" width="7" height="7" rx="1.5" />
              <rect x="14" y="3" width="7" height="7" rx="1.5" />
              <rect x="3" y="14" width="7" height="7" rx="1.5" />
              <rect x="14" y="14" width="7" height="7" rx="1.5" />
            </svg>
            <span className="retail-header-nav-label">{l10n.getString('retail-header-workspaces-title')}</span>
          </button>
        )}
        {displayName && (
          <div className="retail-header-cashier">
            <span className="retail-header-avatar" aria-hidden="true">
              {displayName.trim().charAt(0).toUpperCase()}
            </span>
            <span className="retail-header-cashier-name">{displayName}</span>
          </div>
        )}
        {(dateStr || timeStr) && (
          <span className="retail-header-clock">
            {timeStr && <span className="retail-header-time">{timeStr}</span>}
            <span className="retail-header-clock-meta">
              {dateStr && <span className="retail-header-date">{dateStr}</span>}
              {shiftDuration && <span className="retail-header-duration">{shiftDuration}</span>}
            </span>
          </span>
        )}
      </div>
    </header>
  );
}
