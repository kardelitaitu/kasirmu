import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';
import { sectionBadgeLabel } from './sectionBadgeLabel';

interface SectionCounts {
  total: number;
  occupied: number;
}

interface SectionTabsProps {
  sections: string[];
  selectedSection: string | null;
  allTotal: number;
  allOccupied: number;
  getSectionCounts: (section: string) => SectionCounts;
  onSelectSection: (section: string | null) => void;
  onManageSections: () => void;
  manageSectionsLabel: string;
}

export function SectionTabs({
  sections,
  selectedSection,
  allTotal,
  allOccupied,
  getSectionCounts,
  onSelectSection,
  onManageSections,
  manageSectionsLabel,
}: SectionTabsProps) {
  return (
    <div className="tables-sections">
      <Button
        variant="ghost"
        size="sm"
        className={`tables-section-btn ${selectedSection === null ? 'active' : ''}`}
        onClick={() => onSelectSection(null)}
      >
        <span className="tables-section-label">
          <Localized id="tables-all">All</Localized>
        </span>
        {allTotal > 0 && (
          <span
            className={`tables-section-badge${allOccupied > 0 ? ' tables-section-badge--occupied' : ''}`}
            data-testid="tables-section-badge-all"
          >
            {sectionBadgeLabel(allTotal, allOccupied)}
          </span>
        )}
      </Button>
      {sections.map((section) => {
        const counts = getSectionCounts(section);
        return (
          <Button
            variant="ghost"
            size="sm"
            key={section}
            className={`tables-section-btn ${selectedSection === section ? 'active' : ''}`}
            onClick={() => onSelectSection(section)}
          >
            <span className="tables-section-label">{section}</span>
            {counts.total > 0 && (
              <span
                className={`tables-section-badge${counts.occupied > 0 ? ' tables-section-badge--occupied' : ''}`}
                data-testid={`tables-section-badge-${section}`}
              >
                {sectionBadgeLabel(counts.total, counts.occupied)}
              </span>
            )}
          </Button>
        );
      })}
      <Button
        variant="ghost"
        size="sm"
        className="tables-manage-sections-btn"
        data-testid="tables-manage-sections-btn"
        onClick={onManageSections}
        title={manageSectionsLabel}
      >
        <span>⚙️ <Localized id="tables-manage-sections"><span>Manage Sections</span></Localized></span>
      </Button>
    </div>
  );
}
