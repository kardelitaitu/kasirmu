/* eslint-disable jsx-a11y/no-noninteractive-tabindex */
import { useCallback, useState, useEffect, useRef } from 'react';
import { requiredLocalized } from '@/components/requiredLocalized';
import type { CSSProperties } from 'react';
import { Localized } from '@/components/Localized';
import { useLocalization } from '@fluent/react';
import { Button } from '@/components/Button';
import { Modal } from '@/components/Modal';
import {
  formatMoney,
  COURSES,
  courseEmoji,
  courseLabel,
  type CartLine,
  type CourseId,
  type LineId,
} from '@/types/domain';
import { animDuration } from '@/utils/animation';
import { triggerInteraction } from '@/utils/interaction';
import { useSwipe } from '@/hooks/useSwipe';
import { lineThumbnail } from '../utils/cartCalculations';

// ── Swipeable cart line item ──────────────────────────────────────────

/** Minus icon SVG */
function MinusIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

/** Plus icon SVG */
function PlusIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

/** Note / Pencil icon SVG */
function NoteIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="13" height="13" aria-hidden="true">
      <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7" />
      <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z" />
    </svg>
  );
}

/** Sliders icon for modifier customization */
function SlidersIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="13" height="13" aria-hidden="true">
      <line x1="4" y1="21" x2="4" y2="14" />
      <line x1="4" y1="10" x2="4" y2="3" />
      <line x1="12" y1="21" x2="12" y2="12" />
      <line x1="12" y1="8" x2="12" y2="3" />
      <line x1="20" y1="21" x2="20" y2="16" />
      <line x1="20" y1="12" x2="20" y2="3" />
      <line x1="1" y1="14" x2="7" y2="14" />
      <line x1="9" y1="8" x2="15" y2="8" />
      <line x1="17" y1="16" x2="23" y2="16" />
    </svg>
  );
}

export interface CartLineItemProps {
  line: CartLine;
  onRemove: (line: CartLine) => void;
  onDecreaseQty: (line: CartLine) => void;
  onIncreaseQty: (line: CartLine) => void;
  onOverride?: (line: CartLine) => void;
  /**
   * Update or remove the kitchen / special instruction note for this line.
   */
  onUpdateNote?: ((lineId: LineId, note: string) => void) | undefined;
  /**
   * Assign a course to this line (restaurant coursing).
   *
   * When omitted the course chip is not rendered at all, so the retail path
   * and every unit test that does not care about coursing are unaffected.
   */
  onAssignCourse?: (lineId: LineId, courseId: CourseId) => void;
  /**
   * Edit modifiers for this line item.
   */
  onEditModifiers?: ((line: CartLine) => void) | undefined;
  /**
   * Id of the line whose course dropdown is open. Held by the panel rather
   * than per line so only one dropdown can be open at a time.
   */
  courseMenuLine?: LineId | null;
  onCourseMenuLineChange?: (lineId: LineId | null) => void;
  /**
   * Registers the line DOM node so the parent can move focus during
   * keyboard navigation (↑ / ↓). When omitted the line is rendered
   * focusless (e.g. in unit-test environments that don't render a DOM).
   */
  registerRef?: (lineId: LineId, el: HTMLDivElement | null) => void;
}


type CartLineL10n = ReturnType<typeof useLocalization>['l10n'];

// skipcq: JS-0067 -- ES module scope, not the global scope
function CartLineIdentity({ line, thumbnail }: {
  line: CartLine;
  thumbnail: ReturnType<typeof lineThumbnail>;
}) {
  return (
    <div className="pos-cart-line-order-row1">
      <span
        className="pos-cart-line-thumb"
        style={{ '--thumb-hue': thumbnail.hue } as CSSProperties}
        aria-hidden="true"
      >
        {thumbnail.initial}
      </span>
      <div className="pos-cart-line-name">
        {line.name ?? line.sku}
      </div>
      {line.dispatchedQty !== undefined && line.dispatchedQty >= line.qty && (
        <span className="pos-cart-line-dispatched-badge" data-testid="cart-line-dispatched-badge">
          <Localized id="pos-line-status-sent">
            <span>Sent</span>
          </Localized>
        </span>
      )}
      {line.dispatchedQty !== undefined && line.dispatchedQty < line.qty && (
        <span className="pos-cart-line-draft-badge" data-testid="cart-line-draft-badge">
          <Localized id="pos-line-status-new">
            <span>New</span>
          </Localized>
        </span>
      )}
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CartLineCourse({ line, l10n, courseOpen, onAssignCourse, onCourseMenuLineChange }: {
  line: CartLine;
  l10n: CartLineL10n;
  courseOpen: boolean;
  onAssignCourse: CartLineItemProps['onAssignCourse'];
  onCourseMenuLineChange: CartLineItemProps['onCourseMenuLineChange'];
}) {
  return (
    <>
    {onAssignCourse && (
      <span className="pos-cart-line-course">
        <button
          type="button"
          className={`pos-cart-course-chip${line.courseId ? ' pos-cart-course-chip--set' : ''}${line.coursingStatus === 'fired' ? ' pos-cart-course-chip--fired' : line.coursingStatus === 'hold' ? ' pos-cart-course-chip--hold' : ''}`}
          onClick={(e) => {
            e.stopPropagation();
            onCourseMenuLineChange?.(courseOpen ? null : line.id);
          }}
          aria-label={l10n.getString('retail-cart-course-aria', { name: line.name ?? line.sku })}
          aria-expanded={courseOpen}
          data-testid="cart-line-course-chip"
        >
          {line.courseId ? (
            <>
              <span>{courseEmoji(line.courseId)} {courseLabel(line.courseId)}</span>
              {line.coursingStatus === 'fired' && (
                <span
                  className="pos-cart-course-status-badge pos-cart-course-status-badge--fired"
                  data-testid="cart-line-course-status-fired"
                >
                  ✓
                </span>
              )}
              {line.coursingStatus === 'hold' && (
                <span
                  className="pos-cart-course-status-badge pos-cart-course-status-badge--hold"
                  data-testid="cart-line-course-status-hold"
                >
                  ⏸
                </span>
              )}
            </>
          ) : (
            'Course'
          )}
        </button>
        {courseOpen && (
          <span
            className="pos-cart-course-dropdown"
            role="listbox"
            aria-label={l10n.getString('select-course-aria')}
            data-testid="cart-line-course-dropdown"
          >
            <button
              type="button"
              className={`pos-cart-course-option${!line.courseId ? ' pos-cart-course-option--active' : ''}`}
              role="option"
              aria-selected={!line.courseId}
              data-testid="cart-line-course-option-none"
              onClick={(e) => {
                e.stopPropagation();
                onAssignCourse(line.id, '');
                onCourseMenuLineChange?.(null);
              }}
            >
              <Localized id="retail-course-none">
                <span>None</span>
              </Localized>
            </button>
            {COURSES.map((c) => (
              <button
                key={c.id}
                type="button"
                className={`pos-cart-course-option${line.courseId === c.id ? ' pos-cart-course-option--active' : ''}`}
                role="option"
                aria-selected={line.courseId === c.id}
                data-testid={`cart-line-course-option-${c.id}`}
                onClick={(e) => {
                  e.stopPropagation();
                  onAssignCourse(line.id, c.id);
                  onCourseMenuLineChange?.(null);
                }}
              >
                {c.emoji} {c.label}
              </button>
            ))}
          </span>
        )}
      </span>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CartLineNoteModifierButtons({ line, l10n, onUpdateNote, onEditModifiers, openNoteEditor }: {
  line: CartLine;
  l10n: CartLineL10n;
  onUpdateNote: CartLineItemProps['onUpdateNote'];
  onEditModifiers: CartLineItemProps['onEditModifiers'];
  openNoteEditor: () => void;
}) {
  return (
    <>
    {onUpdateNote && (
      <button
        type="button"
        className={`pos-cart-line-note-btn${line.note ? ' pos-cart-line-note-btn--active' : ''}`}
        onClick={(e) => {
          e.stopPropagation();
          openNoteEditor();
        }}
        aria-label={line.note ? `${requiredLocalized(l10n, 'pos-cart-line-edit-note')}: ${line.note}` : (requiredLocalized(l10n, 'pos-cart-line-add-note'))}
        data-testid="cart-line-note-btn"
      >
        <NoteIcon />
      </button>
    )}

    {onEditModifiers && (!line.modifiers || line.modifiers.length === 0) && (
      <button
        type="button"
        className="pos-cart-line-modifier-btn"
        onClick={(e) => {
          e.stopPropagation();
          onEditModifiers(line);
        }}
        aria-label={requiredLocalized(l10n, 'pos-cart-line-customize-aria')}
        data-testid="cart-line-add-modifier-btn"
      >
        <SlidersIcon />
      </button>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CartLineModifiers({ line, l10n, onEditModifiers, onOverride }: {
  line: CartLine;
  l10n: CartLineL10n;
  onEditModifiers: CartLineItemProps['onEditModifiers'];
  onOverride: CartLineItemProps['onOverride'];
}) {
  return (
    <>
    {((line.modifiers && line.modifiers.length > 0) || onOverride) && (
      <div className="pos-cart-line-modifiers" data-testid="cart-line-modifiers">
        {line.modifiers?.map((m) => (
          <span key={`${m.groupId}-${m.modifierId}`} className="pos-cart-line-modifier-tag">
            {m.modifierName}
            {m.priceMinor > 0 && (
              <span className="pos-cart-line-modifier-price">
                {' '}(+{formatMoney({ minor_units: m.priceMinor, currency: line.unit_price.currency })})
              </span>
            )}
          </span>
        ))}
        {onEditModifiers && (line.modifiers?.length ?? 0) > 0 && (
          <button
            type="button"
            className="pos-cart-line-edit-modifiers-btn"
            onClick={(e) => {
              e.stopPropagation();
              onEditModifiers(line);
            }}
            aria-label={requiredLocalized(l10n, 'edit-modifiers')}
            data-testid="cart-line-edit-modifiers-btn"
          >
            {requiredLocalized(l10n, 'edit-modifiers')}
          </button>
        )}
        {onOverride && (
          <button
            type="button"
            className="pos-cart-line-modifier-btn"
            onClick={(e) => {
              e.stopPropagation();
              onOverride(line);
            }}
            aria-label={l10n.getString('pos-cart-line-override-aria', { name: line.name ?? line.sku }, 'Override price')}
            data-testid="cart-line-override-btn"
          >
            <span aria-hidden="true">$</span>
          </button>
        )}
      </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CartLineNoteModal({ line, l10n, showNoteModal, setShowNoteModal, noteDraft, setNoteDraft, onUpdateNote }: {
  line: CartLine;
  l10n: CartLineL10n;
  showNoteModal: boolean;
  setShowNoteModal: (value: boolean) => void;
  noteDraft: string;
  setNoteDraft: (value: string) => void;
  onUpdateNote: CartLineItemProps['onUpdateNote'];
}) {
  return (
    <>
  {/* Note editor modal */}
  {showNoteModal && (
    <Modal
      open={showNoteModal}
      onClose={() => setShowNoteModal(false)}
      title={requiredLocalized(l10n, 'pos-cart-line-note-title')}
      className="pos-cart-line-note-modal"
      footer={
        <div className="pos-cart-note-modal-actions">
          {line.note && (
            <Button
              variant="ghost"
              size="md"
              onClick={() => {
                onUpdateNote?.(line.id, '');
                setShowNoteModal(false);
              }}
              data-testid="cart-line-note-clear-btn"
            >
              <Localized id="pos-cart-line-note-clear">
                <span>Clear</span>
              </Localized>
            </Button>
          )}
          <Button
            variant="ghost"
            size="md"
            onClick={() => setShowNoteModal(false)}
          >
            <Localized id="cancel">
              <span>Cancel</span>
            </Localized>
          </Button>
          <Button
            variant="primary"
            size="md"
            onClick={() => {
              onUpdateNote?.(line.id, noteDraft);
              setShowNoteModal(false);
            }}
            data-testid="cart-line-note-save-btn"
          >
            <Localized id="save">
              <span>Save</span>
            </Localized>
          </Button>
        </div>
      }
    >
      <div className="pos-cart-note-modal-body">
        <p className="pos-cart-note-modal-item-name">{line.name ?? line.sku}</p>
        <textarea
          className="pos-cart-note-input"
          rows={3}
          value={noteDraft}
          onChange={(e) => setNoteDraft(e.target.value)}
          // The placeholder is not an accessible name: it disappears the
          // moment the cashier types, and axe flags a control named only by
          // one. The modal's own title is the honest label.
          aria-label={requiredLocalized(l10n, 'pos-cart-line-note-title')}
          placeholder={requiredLocalized(l10n, 'pos-cart-line-note-placeholder')}
          data-testid="cart-line-note-input"
          maxLength={200}
        />
      </div>
    </Modal>
  )}
    </>
  );
}

export function CartLineItem({
  line,
  onRemove,
  onDecreaseQty,
  onIncreaseQty,
  onOverride,
  onUpdateNote,
  onAssignCourse,
  onEditModifiers,
  courseMenuLine = null,
  onCourseMenuLineChange,
  registerRef,
}: CartLineItemProps) {
  const { l10n } = useLocalization();
  const [revealed, setRevealed] = useState(false);
  const [exiting, setExiting] = useState(false);
  const [qtyFlash, setQtyFlash] = useState(false);
  const [showNoteModal, setShowNoteModal] = useState(false);
  const [noteDraft, setNoteDraft] = useState('');
  const openNoteEditor = useCallback(() => {
    setNoteDraft(line.note ?? '');
    setShowNoteModal(true);
  }, [line.note]);
  const prevQty = useRef(line.qty);
  const swipe = useSwipe({
    onSwipeLeft: () => setRevealed(true),
    onSwipeRight: () => setRevealed(false),
  });
  // Compute once per render.
  const thumbnail = lineThumbnail(String(line.name ?? line.sku));
  // Only meaningful when the caller passed onAssignCourse; the chip renders
  // on that condition too, so a line without coursing never reaches here.
  const courseOpen = !!onAssignCourse && courseMenuLine === line.id;

  const MS_200 = animDuration(200);

  // When exit animation starts, remove the line after it completes.
  useEffect(() => {
    if (!exiting) return;
    const timer = setTimeout(() => onRemove(line), MS_200);
    return () => clearTimeout(timer);
  }, [exiting, onRemove, line, MS_200]);

  // Flash + click on qty change.
  useEffect(() => {
    if (prevQty.current !== line.qty) {
      prevQty.current = line.qty;
      setQtyFlash(true);
      triggerInteraction('qty-change');
      const timer = setTimeout(() => setQtyFlash(false), 350);
      return () => clearTimeout(timer);
    }
  }, [line.qty]);

  const handleRemove = useCallback(() => {
    setExiting(true);
    setRevealed(false);
    triggerInteraction('remove-item');
  }, []);

  return (
    <div
      className={`pos-cart-line-wrap ${revealed ? 'pos-cart-line-wrap--revealed' : ''} ${exiting ? 'pos-cart-line-wrap--exiting' : ''} ${qtyFlash ? 'pos-cart-line-wrap--qty-flash' : ''}`}
      {...swipe}
    >
      <div
        className="pos-cart-line"
        ref={(el) => registerRef?.(line.id, el)}
        tabIndex={0}
        data-line-id={line.id}
        data-testid="cart-panel-line-item"
        role="group"
        aria-label={l10n.getString('pos-cart-line-aria', { sku: String(line.sku), qty: String(line.qty), amount: formatMoney(line.unit_price) })}
      >
        {/* 1 — Left container: The Order (2 rows) */}
        <div className="pos-cart-line-order pos-cart-line-info">
          {/* Row 1: Item Identity & Badges */}
          <CartLineIdentity line={line} thumbnail={thumbnail} />

          {/* Row 2: Price, Modifiers, Course, Notes */}
          <div className="pos-cart-line-order-row2">
            <div className="pos-cart-line-price">
              <span className="pos-cart-line-total">
                {formatMoney({
                  minor_units: line.unit_price.minor_units * line.qty,
                  currency: line.unit_price.currency,
                })}
              </span>
              {line.qty > 1 ? (
                <span className="pos-cart-line-unit-rate">
                  (<span className="pos-cart-line-price-at">@</span> {formatMoney(line.unit_price)})
                </span>
              ) : (
                <span className="pos-cart-line-price-at" style={{ display: 'none' }}>@</span>
              )}
            </div>

            <CartLineCourse
              line={line}
              l10n={l10n}
              courseOpen={courseOpen}
              onAssignCourse={onAssignCourse}
              onCourseMenuLineChange={onCourseMenuLineChange}
            />

            <CartLineNoteModifierButtons
              line={line}
              l10n={l10n}
              onUpdateNote={onUpdateNote}
              onEditModifiers={onEditModifiers}
              openNoteEditor={openNoteEditor}
            />

            <CartLineModifiers
              line={line}
              l10n={l10n}
              onEditModifiers={onEditModifiers}
              onOverride={onOverride}
            />

            {line.note && (
              <div
                className="pos-cart-line-note-badge"
                data-testid="cart-line-note"
                onClick={(e) => {
                  e.stopPropagation();
                  openNoteEditor();
                }}
                role="button"
                tabIndex={0}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.stopPropagation();
                    openNoteEditor();
                  }
                }}
                aria-label={line.note}
              >
                <span className="pos-cart-line-note-icon" aria-hidden="true">📝</span>
                <span className="pos-cart-line-note-text">{line.note}</span>
              </div>
            )}
          </div>
        </div>

        {/* 2 — Right container: Controls (-/+ and Close) */}
        <div className="pos-cart-line-controls-wrap">
          <div className="pos-cart-line-controls">
            <button
              type="button"
              className="pos-cart-qty-btn"
              onClick={() => onDecreaseQty(line)}
              disabled={line.qty <= 1}
              aria-label={l10n.getString('pos-cart-line-decrease-aria', { sku: String(line.sku) })}
            >
              <MinusIcon />
            </button>
            <span className="pos-cart-qty-value" aria-label={l10n.getString('pos-cart-line-qty-aria', { qty: String(line.qty) })}>
              {line.qty}
            </span>
            <button
              type="button"
              className="pos-cart-qty-btn"
              onClick={() => onIncreaseQty(line)}
              aria-label={l10n.getString('pos-cart-line-increase-aria', { sku: String(line.sku) })}
            >
              <PlusIcon />
            </button>
          </div>

          <button
            type="button"
            className="pos-cart-line-remove"
            onClick={handleRemove}
            aria-label={l10n.getString('pos-cart-line-remove-aria', { sku: String(line.sku) })}
          >
            <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <line x1="18" y1="6" x2="6" y2="18" />
              <line x1="6" y1="6" x2="18" y2="18" />
            </svg>
          </button>
        </div>

        {/* Category ribbon */}
        {line.category && (
          <span
            className="pos-cart-line-ribbon"
            style={{ '--thumb-hue': thumbnail.hue } as CSSProperties}
            aria-hidden="true"
          />
        )}
      </div>

      {/* Revealed swipe action */}
      <div className="pos-cart-line-swipe-action" aria-hidden={!revealed}>
        <button
          type="button"
          className="pos-cart-line-swipe-remove"
          onClick={handleRemove}
          aria-label={l10n.getString('pos-cart-line-swipe-remove-aria', { sku: String(line.sku) })}
        >
          <Localized id="pos-cart-remove">
            <span>Remove</span>
          </Localized>
        </button>
      </div>

      <CartLineNoteModal
        line={line}
        l10n={l10n}
        showNoteModal={showNoteModal}
        setShowNoteModal={setShowNoteModal}
        noteDraft={noteDraft}
        setNoteDraft={setNoteDraft}
        onUpdateNote={onUpdateNote}
      />
    </div>
  );
}
