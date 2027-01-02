import { Localized, type ReactLocalization } from '@fluent/react';
import { formatMoney } from '@/types/domain';
import type { Table } from '@/api/tables';
import type { HeldCartRow } from '@/api/sales';
import type { ReservationDetails } from './tableReservationDetails';
import { ReservationDetailsCard } from './ReservationDetailsCard';
import { elapsedBillMinutes } from './tableBillElapsed';
import { tableSectionLabel } from './tableSectionLabel';

interface TableDetailSummaryProps { table: Table; statusLabel: string; activeBill: HeldCartRow | null; reservation: ReservationDetails | null; l10n: ReactLocalization; }

export function TableDetailSummary({ table, statusLabel, activeBill, reservation, l10n }: TableDetailSummaryProps) {
  return <>
    <h2>{table.name}</h2>
    <p><Localized id="tables-capacity-label" vars={{ capacity: table.capacity }}><span>Capacity: {table.capacity}</span></Localized></p>
    <p><Localized id="tables-status-label" vars={{ status: statusLabel }}><span>Status: {statusLabel}</span></Localized></p>
    <p><Localized id="tables-section-label" vars={{ section: tableSectionLabel(table.section) }}><span>Section: {tableSectionLabel(table.section)}</span></Localized></p>
    {reservation && <ReservationDetailsCard reservation={reservation} l10n={l10n} />}
    {activeBill && !reservation && <div className="tables-active-bill-info"><div className="tables-active-bill-title"><Localized id="tables-active-tab-label" vars={{ label: activeBill.label }}><span>Active Tab: {activeBill.label}</span></Localized></div><div className="tables-active-bill-meta">{l10n.getString('retail-cart-items', { count: activeBill.item_count }, activeBill.item_count + ' items')} · {formatMoney({ minor_units: activeBill.total_minor, currency: activeBill.currency })}{activeBill.created_at && <> · ⏱️ {elapsedBillMinutes(activeBill.created_at)}m</>}</div></div>}
  </>;
}
