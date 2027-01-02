import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface FloorplanStateProps {
  loading: boolean;
  hasTables: boolean;
  showEmpty: boolean;
  selectedSection: string | null;
  onAddTable: () => void;
  onShowAll: () => void;
}

export function FloorplanState({ loading, hasTables, showEmpty, selectedSection, onAddTable, onShowAll }: FloorplanStateProps) {
  if (loading && !hasTables) return <div className="tables-loading" role="status"><span className="tables-loading-spinner" aria-hidden="true" /><Localized id="loading">Loading…</Localized></div>;
  if (!showEmpty) return null;
  if (selectedSection === null) return (
    <div className="tables-empty">
      <span className="tables-empty-icon" aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" width="32" height="32"><rect x="3" y="3" width="7" height="7" rx="1" /><rect x="14" y="3" width="7" height="7" rx="1" /><rect x="14" y="14" width="7" height="7" rx="1" /><rect x="3" y="14" width="7" height="7" rx="1" /></svg></span>
      <p className="tables-empty-title"><Localized id="tables-empty">No tables configured yet.</Localized></p>
      <p className="tables-empty-desc"><Localized id="tables-empty-desc">Add tables to build your floor plan.</Localized></p>
      <Button variant="primary" size="sm" data-testid="tables-empty-add-table-btn" onClick={onAddTable}><Localized id="tables-add-table"><span>+ Add Table</span></Localized></Button>
    </div>
  );
  return <div className="tables-empty"><span className="tables-empty-icon" aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" width="32" height="32"><rect x="3" y="3" width="7" height="7" rx="1" /><rect x="14" y="3" width="7" height="7" rx="1" /><rect x="14" y="14" width="7" height="7" rx="1" /><rect x="3" y="14" width="7" height="7" rx="1" /></svg></span><p className="tables-empty-title"><Localized id="tables-empty-filtered">No tables in this section.</Localized></p><Button variant="ghost" size="sm" onClick={onShowAll}><Localized id="tables-all">All</Localized></Button></div>;
}
