import type { FormEvent } from "react";
import { Localized, type ReactLocalization } from "@fluent/react";
import { requiredLocalized } from "@/components";
import { Button } from "@/components/Button";
import type { TableModalState } from "./tableModalState";
import { parseReservationPartySize } from "./parseReservationPartySize";
interface TableEditorModalProps {
  tableModal: TableModalState;
  sections: string[];
  tableModalSaving: boolean;
  tableModalError: string | null;
  l10n: ReactLocalization;
  onClose: () => void;
  onSubmit: (event: FormEvent) => void;
  onChange: (next: TableModalState) => void;
}
export function TableEditorModal({
  tableModal,
  sections,
  tableModalSaving,
  tableModalError,
  l10n,
  onClose,
  onSubmit,
  onChange,
}: TableEditorModalProps) {
  return (
    <div
      className="tables-modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="tables-modal-title"
    >
      <div className="tables-modal-dialog">
        <div className="tables-modal-header">
          <h2 id="tables-modal-title">
            <Localized
              id={tableModal.id ? "tables-edit-table" : "tables-add-table"}
            >
              <span>{tableModal.id ? "Edit Table" : "Add Table"}</span>
            </Localized>
          </h2>
          <button
            type="button"
            className="tables-modal-close-btn"
            onClick={onClose}
            aria-label={requiredLocalized(l10n, "close")}
          >
            ✕
          </button>
        </div>
        <form onSubmit={onSubmit} className="tables-modal-form">
          <div className="tables-modal-field">
            <label htmlFor="table-modal-name">
              {l10n.getString("tables-name-label")}
              <input
                id="table-modal-name"
                type="text"
                required
                value={tableModal.name}
                onChange={(e) =>
                  onChange({ ...tableModal, name: e.target.value })
                }
                placeholder={l10n.getString("tables-name-placeholder")}
              />
            </label>
          </div>
          <div className="tables-modal-field">
            <label htmlFor="table-modal-section">
              {l10n.getString("tables-section-input-label")}
              <input
                id="table-modal-section"
                type="text"
                value={tableModal.section}
                onChange={(e) =>
                  onChange({ ...tableModal, section: e.target.value })
                }
                placeholder={l10n.getString("tables-section-placeholder")}
              />
            </label>
            {sections.length > 0 && (
              <div className="tables-modal-section-chips">
                {sections.map((section) => (
                  <button
                    key={section}
                    type="button"
                    className={
                      "tables-modal-chip " +
                      (tableModal.section === section ? "active" : "")
                    }
                    onClick={() => onChange({ ...tableModal, section })}
                  >
                    {section}
                  </button>
                ))}
              </div>
            )}
          </div>
          <div className="tables-modal-row">
            <div className="tables-modal-field" style={{ flex: 1 }}>
              <label htmlFor="table-modal-capacity">
                {l10n.getString("tables-capacity-input-label")}
                <input
                  id="table-modal-capacity"
                  type="number"
                  min="1"
                  max="50"
                  value={tableModal.capacity}
                  onChange={(e) =>
                    onChange({
                      ...tableModal,
                      capacity: parseReservationPartySize(e.target.value),
                    })
                  }
                />
              </label>
            </div>
            <div className="tables-modal-field" style={{ flex: 1 }}>
              <label htmlFor="table-modal-shape">
                {l10n.getString("tables-shape-label")}
                <select
                  id="table-modal-shape"
                  value={tableModal.shape}
                  onChange={(e) =>
                    onChange({ ...tableModal, shape: e.target.value })
                  }
                >
                  <option value="circle">
                    {l10n.getString("tables-shape-circle")}
                  </option>
                  <option value="square">
                    {l10n.getString("tables-shape-square")}
                  </option>
                  <option value="rectangle">
                    {l10n.getString("tables-shape-rectangle")}
                  </option>
                  <option value="booth">
                    {l10n.getString("tables-shape-booth")}
                  </option>
                </select>
              </label>
            </div>
          </div>
          {tableModalError && (
            <div className="tables-action-error" role="alert">
              <span className="tables-action-error-detail">
                {tableModalError}
              </span>
            </div>
          )}
          <div className="tables-modal-footer">
            <Button
              variant="primary"
              type="submit"
              state={tableModalSaving ? "processing" : "ready"}
              disabled={!tableModal.name.trim()}
            >
              <Localized id="tables-save-table">
                <span>Save Table</span>
              </Localized>
            </Button>
            <Button variant="ghost" type="button" onClick={onClose}>
              <Localized id="cancel">
                <span>Cancel</span>
              </Localized>
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
