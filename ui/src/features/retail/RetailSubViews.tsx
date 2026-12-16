import { useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components';
import SalesHistoryScreen from '@/features/sales/SalesHistoryScreen';
import TableManagementScreen from '@/features/tables/TableManagementScreen';
import ProductLookupScreen from '@/features/products/ProductLookupScreen';
import RetailHeader from './RetailHeader';
import type { ProductDto } from '@/api/products';

// ── Sales History sub-view ──────────────────────────────────────────

interface SalesHistoryViewProps {
  onBack: () => void;
}

/** Sales History full-screen sub-view — reuses RetailHeader in minimal variant. */
export function SalesHistoryView({ onBack }: SalesHistoryViewProps) {
  const { l10n } = useLocalization();
  return (
    <div className="retail-pos">
      <RetailHeader
        variant="minimal"
        title={requiredLocalized(l10n, 'retail-fn-history')}
        onBack={onBack}
        skipTarget="retail-subview-main"
      />
      <main id="retail-subview-main">
        <SalesHistoryScreen hideTitle />
      </main>
    </div>
  );
}

// ── Table Management sub-view ──────────────────────────────────────

interface TableManagementViewProps {
  onBack: () => void;
}

/** Table Management full-screen sub-view — reuses RetailHeader in minimal variant. */
export function TableManagementView({ onBack }: TableManagementViewProps) {
  const { l10n } = useLocalization();
  return (
    <div className="retail-pos">
      <RetailHeader
        variant="minimal"
        title={requiredLocalized(l10n, 'tables-title')}
        onBack={onBack}
        skipTarget="retail-subview-main"
      />
      <main id="retail-subview-main">
        <TableManagementScreen hideTitle />
      </main>
    </div>
  );
}

// ── Stock Inquiry sub-view ─────────────────────────────────────────

interface StockInquiryViewProps {
  onBack: () => void;
  onAddProduct: (p: ProductDto) => void;
}

/** Stock Inquiry full-screen sub-view — reuses RetailHeader in minimal variant. */
export function StockInquiryView({ onBack, onAddProduct }: StockInquiryViewProps) {
  const { l10n } = useLocalization();
  return (
    <div className="retail-pos">
      <RetailHeader
        variant="minimal"
        title={requiredLocalized(l10n, 'retail-fn-stok')}
        onBack={onBack}
        skipTarget="retail-subview-main"
      />
      <main id="retail-subview-main">
        <ProductLookupScreen onAddProduct={(p) => onAddProduct({
          sku: p.sku, name: p.name, category: p.category,
          price: p.price, barcode: p.barcode ?? null,
          in_stock: p.inStock, stock_qty: p.stockQty ?? null,
          product_type: p.productType,
          tax_rate_ids: [], created_at: p.createdAt ?? '', price_updated_at: p.priceUpdatedAt ?? '',
        })} />
      </main>
    </div>
  );
}
