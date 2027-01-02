import type { FormEvent } from "react";
import { Localized, type ReactLocalization } from "@fluent/react";
import { requiredLocalized } from "@/components";
import { Button } from "@/components/Button";
import type { Table } from "@/api/tables";

interface SectionManagerProps {
  sections: string[];
  tables: Table[];
  newSectionInput: string;
  editingSectionName: string | null;
  editSectionInput: string;
  l10n: ReactLocalization;
  onClose: () => void;
  onAdd: (event: FormEvent) => void;
  onNewSectionInputChange: (value: string) => void;
  onEditSectionInputChange: (value: string) => void;
  onStartRename: (section: string) => void;
  onCancelRename: () => void;
  onRename: (section: string, name: string) => void;
  onDelete: (section: string) => void;
}

export function SectionManager({
  sections,
  tables,
  newSectionInput,
  editingSectionName,
  editSectionInput,
  l10n,
  onClose,
  onAdd,
  onNewSectionInputChange,
  onEditSectionInputChange,
  onStartRename,
  onCancelRename,
  onRename,
  onDelete,
}: SectionManagerProps) {
  const tableCounts = new Map<string, number>();
  for (const table of tables) {
    const section = table.section || "Main";
    tableCounts.set(section, (tableCounts.get(section) ?? 0) + 1);
  }

  return (
    <div
      className="tables-modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="tables-manage-sections-title"
    >
      <div className="tables-modal-dialog tables-manage-sections-dialog">
        <div className="tables-modal-header">
          <h2 id="tables-manage-sections-title">
            <Localized id="tables-manage-sections-title">
              <span>Manage Sections</span>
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
        <div className="tables-manage-sections-content">
          <form onSubmit={onAdd} className="tables-add-section-form">
            <input
              type="text"
              value={newSectionInput}
              onChange={(e) => onNewSectionInputChange(e.target.value)}
              placeholder={l10n.getString("tables-new-section-placeholder")}
              className="tables-section-input"
              data-testid="tables-new-section-input"
            />
            <Button
              variant="primary"
              type="submit"
              size="sm"
              disabled={!newSectionInput.trim()}
              data-testid="tables-add-section-btn"
            >
              <Localized id="tables-add-section-btn">
                <span>Add Section</span>
              </Localized>
            </Button>
          </form>
          <div className="tables-manage-sections-list">
            {sections.map((section) => {
              const tableCount = tableCounts.get(section) ?? 0;
              const isEditing = editingSectionName === section;
              return (
                <div
                  key={section}
                  className="tables-manage-section-item"
                  data-testid={`tables-manage-section-${section}`}
                >
                  {isEditing ? (
                    <div className="tables-manage-section-edit-row">
                      <input
                        type="text"
                        value={editSectionInput}
                        onChange={(e) =>
                          onEditSectionInputChange(e.target.value)
                        }
                        className="tables-section-input"
                      />
                      <Button
                        variant="primary"
                        size="sm"
                        disabled={
                          !editSectionInput.trim() ||
                          sections.includes(editSectionInput.trim())
                        }
                        onClick={() => onRename(section, editSectionInput)}
                      >
                        <Localized id="save">Save</Localized>
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={onCancelRename}
                      >
                        <Localized id="cancel">Cancel</Localized>
                      </Button>
                    </div>
                  ) : (
                    <>
                      <div className="tables-manage-section-info">
                        <span className="tables-manage-section-name">
                          {section}
                        </span>
                        <span className="tables-manage-section-count">
                          {tableCount > 0 ? (
                            <Localized
                              id="tables-section-table-count"
                              vars={{ count: tableCount }}
                            >
                              <span>{tableCount} tables</span>
                            </Localized>
                          ) : (
                            <Localized id="tables-section-no-tables">
                              <span>0 tables</span>
                            </Localized>
                          )}
                        </span>
                      </div>
                      <div className="tables-manage-section-actions">
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={() => onStartRename(section)}
                          data-testid={`tables-rename-section-${section}`}
                        >
                          <Localized id="tables-rename-section">
                            <span>Rename</span>
                          </Localized>
                        </Button>
                        {section !== "Main" && (
                          <Button
                            variant="danger"
                            size="sm"
                            onClick={() => onDelete(section)}
                            data-testid={`tables-delete-section-${section}`}
                          >
                            <Localized id="tables-delete-section">
                              <span>Delete</span>
                            </Localized>
                          </Button>
                        )}
                      </div>
                    </>
                  )}
                </div>
              );
            })}
          </div>
        </div>
        <div className="tables-modal-footer">
          <Button variant="ghost" type="button" onClick={onClose}>
            <Localized id="close">
              <span>Close</span>
            </Localized>
          </Button>
        </div>
      </div>
    </div>
  );
}
