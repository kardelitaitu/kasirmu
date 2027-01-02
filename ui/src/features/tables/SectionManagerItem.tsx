import { Localized } from "@fluent/react";
import { Button } from "@/components/Button";
import { canRenameSectionInput } from "./sectionListOperations";

interface SectionManagerItemProps {
  section: string;
  sections: string[];
  tableCount: number;
  isEditing: boolean;
  editSectionInput: string;
  onEditSectionInputChange: (value: string) => void;
  onStartRename: (section: string) => void;
  onCancelRename: () => void;
  onRename: (section: string, name: string) => void;
  onDelete: (section: string) => void;
}

export function SectionManagerItem({
  section,
  sections,
  tableCount,
  isEditing,
  editSectionInput,
  onEditSectionInputChange,
  onStartRename,
  onCancelRename,
  onRename,
  onDelete,
}: SectionManagerItemProps) {
  return (
    <div
      className="tables-manage-section-item"
      data-testid={`tables-manage-section-${section}`}
    >
      {isEditing ? (
        <div className="tables-manage-section-edit-row">
          <input
            type="text"
            value={editSectionInput}
            onChange={(event) => onEditSectionInputChange(event.target.value)}
            className="tables-section-input"
          />
          <Button
            variant="primary"
            size="sm"
            disabled={
              !canRenameSectionInput(sections, editSectionInput)
            }
            onClick={() => onRename(section, editSectionInput)}
          >
            <Localized id="save">Save</Localized>
          </Button>
          <Button variant="ghost" size="sm" onClick={onCancelRename}>
            <Localized id="cancel">Cancel</Localized>
          </Button>
        </div>
      ) : (
        <>
          <div className="tables-manage-section-info">
            <span className="tables-manage-section-name">{section}</span>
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
}
