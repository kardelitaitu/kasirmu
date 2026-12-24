/**
 * Dev-mock handlers — catalog domain.
 *
 * Products, product variants, barcode/SKU lookup, categories, currency and
 * exchange rates, and the session-local tax-rate store. Extracted from
 * `tauri-api.ts` by the agent-2 work order
 * (`todo-refactor-devmock-agents-2.md`, phase 2.1); the code is moved
 * verbatim, comments included — only its location changes.
 *
 * Fixture ownership. The product fixtures (`RAW_MOCK_PRODUCTS`,
 * `MOCK_PRODUCTS`) moved here with the handlers that consume them, exactly as
 * `core/mockSeedData.ts` promised they would: "They move when the handler
 * modules that consume them move." `MOCK_PRODUCTS` is re-exported because
 * three domains still read it from the entry router — the sales line builder,
 * the analytics reports, and the demo sale seeder. Those leave in later
 * phases; this re-export is what keeps them working until then.
 *
 * Why `unwrapArgs` is injected instead of imported. It lives in the entry
 * router and is called 32 times there. Importing it back would close a cycle
 * (`tauri-api` → `handlers/catalog` → `tauri-api`), which is the same hazard
 * `core/mockDispatcher.ts` documents for itself. So the three tax mutators
 * take it as their first parameter and are bound to the router's copy in
 * `createCatalogHandlers`.
 */

import type { MockHandler } from '../core/mockDispatcher';
import { MOCK_CATEGORIES, MOCK_CURRENCIES } from '../core/mockSeedData';

/** Signature of the entry router's `{ args }`-envelope unwrapper. */
export type UnwrapArgs = <T extends Record<string, unknown> = Record<string, unknown>>(
  args: unknown,
) => T;

/** Dependencies the entry router lends to this module. */
export interface CatalogDeps {
  unwrapArgs: UnwrapArgs;
}

// ═══════════════════════════════════════════════════════════════════
// PRODUCT FIXTURES
// ═══════════════════════════════════════════════════════════════════

const RAW_MOCK_PRODUCTS = [
  { sku: 'CPU-R7-7800X3D', name: 'AMD Ryzen 7 7800X3D 8-Core', category: 'Processors (CPU)', price: { minor_units: 6250000, currency: 'IDR' }, barcode: '730143314930', in_stock: true, stock_qty: 15, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'CPU-I7-14700K', name: 'Intel Core i7-14700K 20-Core', category: 'Processors (CPU)', price: { minor_units: 6450000, currency: 'IDR' }, barcode: '503203727850', in_stock: true, stock_qty: 10, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'CPU-R5-7600', name: 'AMD Ryzen 5 7600 6-Core', category: 'Processors (CPU)', price: { minor_units: 3150000, currency: 'IDR' }, barcode: '730143314503', in_stock: true, stock_qty: 25, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'GPU-RTX4070TS', name: 'ASUS TUF RTX 4070 Ti Super 16GB', category: 'Graphics Cards (GPU)', price: { minor_units: 14850000, currency: 'IDR' }, barcode: '195553554890', in_stock: true, stock_qty: 8, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'GPU-RX7800XT', name: 'Sapphire PULSE RX 7800 XT 16GB', category: 'Graphics Cards (GPU)', price: { minor_units: 8450000, currency: 'IDR' }, barcode: '489517350567', in_stock: true, stock_qty: 12, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'GPU-RTX4060', name: 'MSI Ventus 2X RTX 4060 8GB', category: 'Graphics Cards (GPU)', price: { minor_units: 4750000, currency: 'IDR' }, barcode: '824142323456', in_stock: true, stock_qty: 20, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'RAM-D5-32GB-CR', name: 'Corsair Vengeance DDR5 32GB 6000MHz', category: 'Memory (RAM)', price: { minor_units: 1850000, currency: 'IDR' }, barcode: '840006698765', in_stock: true, stock_qty: 30, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'RAM-D5-64GB-GS', name: 'G.Skill Trident Z5 RGB 64GB DDR5', category: 'Memory (RAM)', price: { minor_units: 3450000, currency: 'IDR' }, barcode: '848354041234', in_stock: true, stock_qty: 14, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'RAM-D4-16GB-KF', name: 'Kingston Fury Beast 16GB DDR4 3200', category: 'Memory (RAM)', price: { minor_units: 680000, currency: 'IDR' }, barcode: '740617319800', in_stock: true, stock_qty: 45, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'SSD-990PRO-2TB', name: 'Samsung 990 PRO 2TB NVMe M.2 SSD', category: 'Storage (SSD/HDD)', price: { minor_units: 2750000, currency: 'IDR' }, barcode: '887276722340', in_stock: true, stock_qty: 22, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'SSD-P3P-1TB', name: 'Crucial P3 Plus 1TB M.2 NVMe SSD', category: 'Storage (SSD/HDD)', price: { minor_units: 1150000, currency: 'IDR' }, barcode: '649528918900', in_stock: true, stock_qty: 35, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'HDD-ST-4TB', name: 'Seagate BarraCuda 4TB 3.5" HDD', category: 'Storage (SSD/HDD)', price: { minor_units: 1350000, currency: 'IDR' }, barcode: '763649112340', in_stock: true, stock_qty: 18, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'MB-B650-ROG', name: 'ASUS ROG Strix B650-A Gaming WiFi', category: 'Motherboards', price: { minor_units: 3650000, currency: 'IDR' }, barcode: '195553948760', in_stock: true, stock_qty: 9, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'MB-Z790-MSI', name: 'MSI MAG Z790 Tomahawk WiFi LGA1700', category: 'Motherboards', price: { minor_units: 4250000, currency: 'IDR' }, barcode: '824142301230', in_stock: true, stock_qty: 7, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'PSU-RM850X', name: 'Corsair RM850x 850W 80+ Gold Modular', category: 'Power Supply', price: { minor_units: 2150000, currency: 'IDR' }, barcode: '840006601234', in_stock: true, stock_qty: 16, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'COOL-PA120', name: 'Thermalright Peerless Assassin 120 SE', category: 'Cooling & Cases', price: { minor_units: 580000, currency: 'IDR' }, barcode: '784562098120', in_stock: true, stock_qty: 40, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'COOL-KRAKEN360', name: 'NZXT Kraken Elite 360 RGB AIO Liquid', category: 'Cooling & Cases', price: { minor_units: 4450000, currency: 'IDR' }, barcode: '815671018900', in_stock: true, stock_qty: 12, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'PASTE-MX6', name: 'Arctic MX-6 Thermal Paste 4g', category: 'Cooling & Cases', price: { minor_units: 125000, currency: 'IDR' }, barcode: '872767004500', in_stock: true, stock_qty: 60, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  // ── Retail expansion: displays, peripherals, laptops, accessories and services ──
  { sku: 'MON-DELL27-4K', name: 'Dell UltraSharp U2723QE 27" 4K USB-C', category: 'Monitors & Displays', price: { minor_units: 7850000, currency: 'IDR' }, barcode: '884116402012', in_stock: true, stock_qty: 9, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'MON-LG27-QHD', name: 'LG UltraGear 27GR75Q 27" QHD 165Hz', category: 'Monitors & Displays', price: { minor_units: 4250000, currency: 'IDR' }, barcode: '880609192345', in_stock: true, stock_qty: 4, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'KEY-LOGI-MX', name: 'Logitech MX Keys S Wireless Keyboard', category: 'Peripherals', price: { minor_units: 1650000, currency: 'IDR' }, barcode: '097855182400', in_stock: true, stock_qty: 14, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'MOU-LOGI-MX3', name: 'Logitech MX Master 3S Wireless Mouse', category: 'Peripherals', price: { minor_units: 1490000, currency: 'IDR' }, barcode: '097855183506', in_stock: true, stock_qty: 3, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'LAP-ASUS-OLED', name: 'ASUS ROG Zephyrus G14 OLED 14" Ryzen 9', category: 'Laptops', price: { minor_units: 28900000, currency: 'IDR' }, barcode: '197105512345', in_stock: true, stock_qty: 5, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'LAP-LENOVO-PRO', name: 'Lenovo ThinkPad X1 Carbon Gen 12', category: 'Laptops', price: { minor_units: 25400000, currency: 'IDR' }, barcode: '197529001234', in_stock: true, stock_qty: 2, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'CBL-HDMI-2M', name: 'Ugreen HDMI 2.1 8K Cable 2m', category: 'Accessories & Cables', price: { minor_units: 95000, currency: 'IDR' }, barcode: '693667158123', in_stock: true, stock_qty: 120, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'CBL-USB-C-1M', name: 'Anker USB-C 240W Braided Cable 1m', category: 'Accessories & Cables', price: { minor_units: 75000, currency: 'IDR' }, barcode: '194644098765', in_stock: true, stock_qty: 0, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'HUB-UGREEN-7P', name: 'Ugreen 7-in-1 USB-C Docking Hub', category: 'Accessories & Cables', price: { minor_units: 385000, currency: 'IDR' }, barcode: '693667158222', in_stock: true, stock_qty: 18, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'HEAD-SONY-XM5', name: 'Sony WH-1000XM5 Noise Cancelling Headphones', category: 'Accessories & Cables', price: { minor_units: 4790000, currency: 'IDR' }, barcode: '454873613456', in_stock: true, stock_qty: 7, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'retail' },
  { sku: 'SVC-ASSEMBLY', name: 'PC Assembly & Burn-in Service', category: 'Accessories & Cables', price: { minor_units: 350000, currency: 'IDR' }, barcode: null, in_stock: true, stock_qty: 999, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'service' },
  // Restaurant-menu items (product_type: 'restaurant') so the Restaurant POS
  // menu is populated in the E2E dev-mock and a completed restaurant sale
  // feeds the Kitchen Display (KDS) ticket queue. The retail grid filters on
  // product_type, so these never appear in the Store POS grid; its category
  // strip filters restaurant-only categories out for the same reason.
  // ── Hot Drinks ──
  { sku: 'LATTE', name: 'Caffè Latte', category: 'Hot Drinks', price: { minor_units: 45000, currency: 'IDR' }, barcode: '4901234567890', in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'CAPPU', name: 'Cappuccino', category: 'Hot Drinks', price: { minor_units: 42000, currency: 'IDR' }, barcode: '4901234567891', in_stock: true, stock_qty: 40, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'ESPR', name: 'Espresso Shot', category: 'Hot Drinks', price: { minor_units: 28000, currency: 'IDR' }, barcode: '4901234567892', in_stock: true, stock_qty: 60, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'KOPI-T', name: 'Kopi Tubruk', category: 'Hot Drinks', price: { minor_units: 15000, currency: 'IDR' }, barcode: '4901234567900', in_stock: true, stock_qty: 80, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'TEH-T', name: 'Teh Tarik', category: 'Hot Drinks', price: { minor_units: 18000, currency: 'IDR' }, barcode: '4901234567901', in_stock: true, stock_qty: 70, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  // ── Cold Drinks ──
  { sku: 'ICED', name: 'Iced Coffee', category: 'Cold Drinks', price: { minor_units: 32000, currency: 'IDR' }, barcode: '4901234567893', in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'MATCHA', name: 'Matcha Latte', category: 'Cold Drinks', price: { minor_units: 38000, currency: 'IDR' }, barcode: '4901234567895', in_stock: true, stock_qty: 35, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'ES-TEH', name: 'Es Teh Manis', category: 'Cold Drinks', price: { minor_units: 8000, currency: 'IDR' }, barcode: '4901234567902', in_stock: true, stock_qty: 100, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'ES-JERUK', name: 'Es Jeruk Peras', category: 'Cold Drinks', price: { minor_units: 12000, currency: 'IDR' }, barcode: '4901234567903', in_stock: true, stock_qty: 60, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'JUS-ALPUKAT', name: 'Jus Alpukat', category: 'Cold Drinks', price: { minor_units: 20000, currency: 'IDR' }, barcode: '4901234567904', in_stock: true, stock_qty: 40, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'SODA-GEMBIRA', name: 'Soda Gembira', category: 'Cold Drinks', price: { minor_units: 20000, currency: 'IDR' }, barcode: '4901234567905', in_stock: true, stock_qty: 45, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'AIR-MINERAL', name: 'Air Mineral', category: 'Cold Drinks', price: { minor_units: 5000, currency: 'IDR' }, barcode: '4901234567906', in_stock: true, stock_qty: 200, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  // ── Main Food ──
  { sku: 'NASI-GORENG', name: 'Nasi Goreng Spesial', category: 'Food', price: { minor_units: 35000, currency: 'IDR' }, barcode: '4901234567910', in_stock: true, stock_qty: 30, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'MIE-GORENG', name: 'Mie Goreng Jawa', category: 'Food', price: { minor_units: 28000, currency: 'IDR' }, barcode: '4901234567911', in_stock: true, stock_qty: 35, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'AYAM-BAKAR', name: 'Ayam Bakar Madu', category: 'Food', price: { minor_units: 38000, currency: 'IDR' }, barcode: '4901234567912', in_stock: true, stock_qty: 25, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'SATE-AYAM', name: 'Sate Ayam 10 Tusuk', category: 'Food', price: { minor_units: 32000, currency: 'IDR' }, barcode: '4901234567913', in_stock: true, stock_qty: 40, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'SOTO-AYAM', name: 'Soto Ayam', category: 'Food', price: { minor_units: 25000, currency: 'IDR' }, barcode: '4901234567914', in_stock: true, stock_qty: 30, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'RAWON', name: 'Rawon Daging', category: 'Food', price: { minor_units: 35000, currency: 'IDR' }, barcode: '4901234567915', in_stock: true, stock_qty: 20, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'GADO-GADO', name: 'Gado-Gado', category: 'Food', price: { minor_units: 22000, currency: 'IDR' }, barcode: '4901234567916', in_stock: true, stock_qty: 35, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  // ── Appetizers & Sides ──
  { sku: 'CROISS', name: 'Butter Croissant', category: 'Food', price: { minor_units: 35000, currency: 'IDR' }, barcode: '4901234567896', in_stock: true, stock_qty: 45, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'BAKWAN', name: 'Bakwan Sayur', category: 'Food', price: { minor_units: 10000, currency: 'IDR' }, barcode: '4901234567920', in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'TAHU-GORENG', name: 'Tahu Goreng', category: 'Food', price: { minor_units: 12000, currency: 'IDR' }, barcode: '4901234567921', in_stock: true, stock_qty: 60, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'TEMPE-GORENG', name: 'Tempe Goreng', category: 'Food', price: { minor_units: 10000, currency: 'IDR' }, barcode: '4901234567922', in_stock: true, stock_qty: 60, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  // ── Snacks ──
  // The restaurant category rail must not carry an empty "Snack" tab forever;
  // these two make it a restaurant-only category (so the Store POS strip
  // filters it out instead of showing an empty lens).
  { sku: 'KERIPIK-SINGKONG', name: 'Keripik Singkong Balado', category: 'Snack', price: { minor_units: 12000, currency: 'IDR' }, barcode: '4901234567940', in_stock: true, stock_qty: 45, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'PISANG-MOLEN', name: 'Pisang Molen Keju', category: 'Snack', price: { minor_units: 18000, currency: 'IDR' }, barcode: '4901234567941', in_stock: true, stock_qty: 30, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  // ── Desserts ──
  { sku: 'PISANG-GORENG', name: 'Pisang Goreng', category: 'Dessert', price: { minor_units: 15000, currency: 'IDR' }, barcode: '4901234567930', in_stock: true, stock_qty: 40, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'ES-KRIM', name: 'Es Krim Coklat', category: 'Dessert', price: { minor_units: 18000, currency: 'IDR' }, barcode: '4901234567931', in_stock: true, stock_qty: 30, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'KLEPON', name: 'Klepon', category: 'Dessert', price: { minor_units: 12000, currency: 'IDR' }, barcode: '4901234567932', in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
  { sku: 'ES-CAMPUR', name: 'Es Campur', category: 'Dessert', price: { minor_units: 18000, currency: 'IDR' }, barcode: '4901234567933', in_stock: true, stock_qty: 35, tax_rate_ids: [], created_at: new Date().toISOString(), price_updated_at: new Date().toISOString(), product_type: 'restaurant' },
];

// ADR #36/#37: enrich the raw mock catalog with the retail attribute fields
// (brand/rack/notes/unit/cost) and a deterministic popularity score so the
// default popularity sort has visible ordering in dev/demo.
/**
 * The live catalogue the preview mutates.
 *
 * Deliberately a mutable array rather than the frozen fixture: the mutators
 * below used to be stubs that returned a plausible id and changed nothing, which
 * made the browser preview disagree with production in the most misleading way
 * possible — an "Add item" that reports success and leaves the list unchanged.
 * A screen exercising optimistic UI, a filter, or a count then looks correct in
 * the preview and is untestable against it.
 *
 * Module-scope (not per-call) because the dev-mock router is a singleton for the
 * life of the page: the list must survive between invocations, which is exactly
 * what the old stubs prevented. Reloading the page resets it, which is the
 * intended "fresh database" behaviour for a preview.
 */
/**
 * The row type, DERIVED from the fixture rather than restated.
 *
 * Restating it (or widening it to `Record<string, unknown>`) would either drift
 * from the literals or break the three consumers that read this array by property
 * — sales.ts's line builder and tauri-api.ts's lookup both index `sku`,
 * `category` and `price` directly, and an index signature turns those into
 * implicit-any errors at every site.
 */
type MockProductRow = Omit<(typeof RAW_MOCK_PRODUCTS)[number], 'category' | 'barcode'> & {
  /**
   * The category NAME, or null when the item is uncategorised.
   *
   * Widened from the fixture's inferred `string` because null is a real state,
   * not an absence: deleting a category REHOMES its products to no category
   * rather than deleting them, and `ProductDto.category` is nullable for the
   * same reason.
   */
  category: string | null;
  /** Nullable for the same reason as category: an item may carry no barcode. */
  barcode: string | null;
  /** Present on the enriched rows; the raw fixture does not carry it. */
  id?: string;
  cost_minor?: number;
  brand?: string | null;
  rack_location?: string | null;
  notes?: string | null;
  unit?: string | null;
  is_active?: boolean;
  default_supplier_id?: string | null;
  popularity_score?: number;
};

const MOCK_PRODUCTS: MockProductRow[] = RAW_MOCK_PRODUCTS.map((p, i) => ({
  ...p,
  cost_minor: 0,
  brand: p.name.includes('AMD') || p.name.includes('Ryzen') ? 'AMD' : null,
  rack_location: `R-${String(Math.floor(i / 4) + 1).padStart(2, '0')}`, // R-01..R-05
  notes: null,
  unit: 'pcs',
  is_active: true,
  default_supplier_id: null,
  popularity_score: RAW_MOCK_PRODUCTS.length - i, // descending demo ranking
}));

// ═══════════════════════════════════════════════════════════════════
// CATALOG MUTATIONS
//
// The preview's catalogue is REAL mutable state (see MOCK_PRODUCTS). These
// helpers are its only writers, so each one can be read as the contract the
// screens are exercised against.
//
// "category" is the category's NAME on the wire, not an id: ProductDto.category
// is a string, and every consumer joins on it (RestaurantMenu maps its metadata
// by name; RetailPosScreen does categories.find(c => c.name === ...)). A caller
// that passes an id where a name belongs gets an item filed under that id, which
// is precisely the mismatch a preview must not hide.
// ═══════════════════════════════════════════════════════════════════

/** Monotonic suffix so two rows created in the same millisecond stay distinct. */
let mockCatalogSeq = 0;

interface MockProductArgs extends Record<string, unknown> {
  sku?: string;
  name?: string;
  priceMinor?: number;
  currency?: string;
  categoryId?: string | null;
  barcode?: string | null;
  initialStock?: number;
  productType?: string;
  isActive?: boolean;
  costMinor?: number;
  // `null` clears, a string sets, ABSENT keeps — matching `UpdateProductScopedArgs.notes`
// `null` clears, a string sets, ABSENT keeps — matching `UpdateProductScopedArgs.notes`
// (its `notes` field in `crates/kasirmu-bridge/src/products.rs`). Optional rather than `string | null` because
  notes?: string | null;
}

/**
 * Resolve what a caller sent to the NAME a product row stores.
 *
 * Accepts an id or a name, because the two are easy to confuse and the mock's job
 * is to behave like the backend rather than to fail on the ambiguity — the real
 * create receives an id and stores the resolved name. A value matching neither is
 * stored as-is, which surfaces the mismatch in the UI rather than silently filing
 * the row under no category at all.
 */
function mockCategoryNameFor(value: string | null | undefined): string | null {
  if (!value) return null;
  const byId = MOCK_CATEGORIES.find((c) => c.id === value);
  if (byId) return byId.name;
  const byName = MOCK_CATEGORIES.find((c) => c.name === value);
  return byName ? byName.name : value;
}

function createMockProduct(unwrapArgs: UnwrapArgs, args: unknown): { sku: string } {
  const a = unwrapArgs<MockProductArgs>(args);
  mockCatalogSeq += 1;
  const now = new Date().toISOString();
  // The editor mints the SKU (the backend does not); the fallback exists only so
  // a caller that omits it still exercises the insert path.
  const sku = a.sku && a.sku.trim() !== '' ? a.sku : 'SKU-MOCK-' + mockCatalogSeq;
  MOCK_PRODUCTS.push({
    id: 'prod-' + mockCatalogSeq,
    sku,
    name: a.name ?? 'Untitled',
    category: mockCategoryNameFor(a.categoryId),
    price: { minor_units: a.priceMinor ?? 0, currency: a.currency ?? 'IDR' },
    barcode: a.barcode ?? null,
    in_stock: (a.initialStock ?? 0) > 0,
    stock_qty: a.initialStock ?? 0,
    tax_rate_ids: [],
    created_at: now,
    price_updated_at: now,
    product_type: a.productType ?? 'restaurant',
    cost_minor: a.costMinor ?? 0,
    brand: null,
    rack_location: null,
    notes: null,
    unit: 'pcs',
    is_active: a.isActive ?? true,
    default_supplier_id: null,
    popularity_score: MOCK_PRODUCTS.length,
  });
  return { sku };
}

function updateMockProduct(unwrapArgs: UnwrapArgs, args: unknown): { sku: string } {
  const a = unwrapArgs<MockProductArgs>(args);
  const target = MOCK_PRODUCTS.find((p) => p.sku === a.sku);
  if (!target) return { sku: a.sku ?? '' };
  if (a.name !== undefined) target.name = a.name;
  if (a.priceMinor !== undefined) {
    target.price = { minor_units: a.priceMinor, currency: a.currency ?? 'IDR' };
    target.price_updated_at = new Date().toISOString();
  }
  // PATCH semantics, matching UpdateProductScopedArgs: an absent key KEEPS its
  // value, so only assign when the caller actually sent one.
  if (a.categoryId !== undefined) target.category = mockCategoryNameFor(a.categoryId);
  if (a.isActive !== undefined) target.is_active = a.isActive;
  // ⚠️ `notes` is the ONE field a restaurant operator cannot work without, and it was
  // missing here. Modifier GROUPS live in it as JSON — `serializeDraftModifierGroups`
  // (menuEditorLogic.ts:257) writes them there and `getProductModifierGroups`
  // (types/domain.ts:224) reads them back — so a mock that dropped `notes` made the
  // editor's whole Modifier Groups builder a NO-OP: Save reported success, and reopening
  // the item showed an empty form. Measured 2026-10-14 (round 210):
  // `SAVE_DISABLED_AFTER=true`, `GROUP_BACK=0`, `NOTES=`.
  //
  // The core has always accepted it — `UpdateProductScopedArgs.notes` is
// The core has always accepted it — `UpdateProductScopedArgs.notes` is
// `Option<Option<String>>` (the `notes` field in kasirmu-bridge/src/products.rs) with the documented
  // what this mock discarded, which is the worst kind of divergence.
  if (a.notes !== undefined) target.notes = a.notes;
  return { sku: String(target.sku) };
}

function deleteMockProduct(unwrapArgs: UnwrapArgs, args: unknown): null {
  const a = unwrapArgs<{ sku?: string }>(args);
  const idx = MOCK_PRODUCTS.findIndex((p) => p.sku === a.sku);
  if (idx >= 0) MOCK_PRODUCTS.splice(idx, 1);
  return null;
}

interface MockCategoryArgs extends Record<string, unknown> {
  id?: string;
  name?: string;
  colour?: string;
  icon?: string;
}

function createMockCategory(unwrapArgs: UnwrapArgs, args: unknown): { id: string } {
  const a = unwrapArgs<MockCategoryArgs>(args);
  if (!a.id || a.id.trim() === '') mockCatalogSeq += 1;
  const id = a.id && a.id.trim() !== '' ? a.id : 'cat-mock-' + mockCatalogSeq;
  MOCK_CATEGORIES.push({
    id,
    name: a.name ?? 'Untitled',
    colour: a.colour ?? '#6b7280',
    icon: a.icon ?? '',
  });
  return { id };
}

function updateMockCategory(unwrapArgs: UnwrapArgs, args: unknown): { id: string } {
  const a = unwrapArgs<MockCategoryArgs>(args);
  const target = MOCK_CATEGORIES.find((c) => c.id === a.id);
  if (!target) return { id: a.id ?? '' };
  // A rename must carry through to the products filed under the OLD name, or the
  // category and its items part company. The real backend rewrites those rows, so
  // a preview that skipped it would make the divergence invisible.
  const previousName = target.name;
  if (a.name !== undefined) target.name = a.name;
  if (a.colour !== undefined) target.colour = a.colour;
  if (a.icon !== undefined) target.icon = a.icon;
  if (a.name !== undefined && a.name !== previousName) {
    for (const p of MOCK_PRODUCTS) {
      if (p.category === previousName) p.category = a.name;
    }
  }
  return { id: target.id };
}

function deleteMockCategory(unwrapArgs: UnwrapArgs, args: unknown): { affected_products: number } {
  const a = unwrapArgs<{ id?: string }>(args);
  const idx = MOCK_CATEGORIES.findIndex((c) => c.id === a.id);
  if (idx < 0) return { affected_products: 0 };
  const removed = MOCK_CATEGORIES.splice(idx, 1)[0];
  // Mirrors the real contract: the category goes, its products are REHOMED to no
  // category rather than deleted, and the caller is told how many moved.
  let affected = 0;
  for (const p of MOCK_PRODUCTS) {
    if (p.category === removed?.name) {
      p.category = null;
      affected += 1;
    }
  }
  return { affected_products: affected };
}

// ═══════════════════════════════════════════════════════════════════
// TAX RATE STORE
// ═══════════════════════════════════════════════════════════════════

// -- Mock tax rates (B1 contract: session-local, scope/window echo) ----

interface MockTaxScope {
  scope: string;
  legalEntityId: string | null;
  locationId: string | null;
}

interface MockTaxWindow {
  effectiveFrom: string | null;
  effectiveTo: string | null;
}

interface MockTaxRate {
  id: string;
  name: string;
  rate_bps: number;
  is_default: boolean;
  is_inclusive: boolean;
  display_rate: string;
  created_at: string;
  updated_at: string;
  scope: MockTaxScope | null;
  window: MockTaxWindow | null;
}

let mockTaxRates: MockTaxRate[] = [];
let mockTaxSeq = 0;

const GLOBAL_MOCK_SCOPE: MockTaxScope = {
  scope: "global",
  legalEntityId: null,
  locationId: null,
};

function mockTaxDisplayRate(rateBps: number): string {
  return (rateBps / 100).toFixed(2) + "%";
}

/** Map the optional scope args to a mock scope, refusing the both-set
 *  combination exactly like the typed backend validation. */
function mockScopeFromArgs(args: {
  legalEntityId?: string;
  locationId?: string;
}): MockTaxScope {
  if (args.legalEntityId != null && args.locationId != null) {
    throw new Error(
      "legal_entity_id and location_id are mutually exclusive: a tax rate is entity-scoped OR location-scoped OR tenant-global",
    );
  }
  if (args.legalEntityId != null) {
    return { scope: "legal_entity", legalEntityId: args.legalEntityId, locationId: null };
  }
  if (args.locationId != null) {
    return { scope: "location", legalEntityId: null, locationId: args.locationId };
  }
  return GLOBAL_MOCK_SCOPE;
}

/** Echo a stored rate row as the list DTO (top-level snake_case, inner
 *  scope/window camelCase — mirroring the Rust serde attributes). */
function mockTaxRateDto(row: MockTaxRate): MockTaxRate {
  return { ...row };
}

function createMockTaxRate(unwrapArgs: UnwrapArgs, args: unknown): MockTaxRate | null {
  const a = unwrapArgs<{
    name?: string;
    rateBps?: number;
    isDefault?: boolean;
    isInclusive?: boolean;
    legalEntityId?: string;
    locationId?: string;
    effectiveFrom?: string;
    effectiveTo?: string;
  }>(args);
  const scope = mockScopeFromArgs(a);
  const now = new Date().toISOString();
  mockTaxSeq += 1;
  const row: MockTaxRate = {
    id: "tax-rate-" + mockTaxSeq,
    name: a.name ?? "Rate " + mockTaxSeq,
    rate_bps: a.rateBps ?? 0,
    is_default: a.isDefault ?? false,
    is_inclusive: a.isInclusive ?? false,
    display_rate: mockTaxDisplayRate(a.rateBps ?? 0),
    created_at: now,
    updated_at: now,
    scope,
    window: {
      effectiveFrom: a.effectiveFrom ?? null,
      effectiveTo: a.effectiveTo ?? null,
    },
  };
  mockTaxRates.push(row);
  return mockTaxRateDto(row);
}

function listMockTaxRates(args: unknown): MockTaxRate[] {
  void args;
  return mockTaxRates.map(mockTaxRateDto);
}

function updateMockTaxRate(unwrapArgs: UnwrapArgs, args: unknown): MockTaxRate | null {
  const a = unwrapArgs<{
    id?: string;
    name?: string;
    rateBps?: number;
    isDefault?: boolean;
    isInclusive?: boolean;
    legalEntityId?: string;
    locationId?: string;
    effectiveFrom?: string;
    effectiveTo?: string;
  }>(args);
  const row = mockTaxRates.find((r) => r.id === (a.id ?? ""));
  if (row == null) {
    throw new Error("tax rate " + (a.id ?? "") + " not found");
  }
  if (a.name != null) row.name = a.name;
  if (a.rateBps != null) {
    row.rate_bps = a.rateBps;
    row.display_rate = mockTaxDisplayRate(a.rateBps);
  }
  if (a.isDefault != null) row.is_default = a.isDefault;
  if (a.isInclusive != null) row.is_inclusive = a.isInclusive;
  // Scope/window args present route to the tier-scoped write; absent
  // keeps the row's stored scope, mirroring the legacy global-arm update.
  const hasScopeArgs =
    a.legalEntityId != null || a.locationId != null ||
    a.effectiveFrom != null || a.effectiveTo != null;
  if (hasScopeArgs) {
    row.scope = mockScopeFromArgs(a);
    row.window = {
      effectiveFrom: a.effectiveFrom ?? null,
      effectiveTo: a.effectiveTo ?? null,
    };
  }
  row.updated_at = new Date().toISOString();
  return mockTaxRateDto(row);
}

function deleteMockTaxRate(unwrapArgs: UnwrapArgs, args: unknown): null {
  const a = unwrapArgs<{ id?: string }>(args);
  mockTaxRates = mockTaxRates.filter((r) => r.id !== (a.id ?? ""));
  return null;
}

// ═══════════════════════════════════════════════════════════════════
// HANDLER MAP
// ═══════════════════════════════════════════════════════════════════

// Re-exported for the entry router's remaining product readers.
export { MOCK_PRODUCTS };

// Product image assignments (spec 0046b): productId → slot → { hash, position }.
// Mirrors the Rust store's slot 1..=5 + content hash ("first 16 hex chars of
// sha-256") shape ProductImageDto declares (api/products.ts:237-244).
interface MockProductImage {
  slot: number;
  hash: string;
  position: number;
}
const mockProductImages = new Map<string, Map<number, MockProductImage>>();

function mockImageHash(seed: string): string {
  // Deterministic 16-hex digest — the shape matters, the algorithm does not.
  let h = 0x811c9dc5;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, '0').repeat(2).slice(0, 16);
}

function listMockProductImages(productId: string | undefined): MockProductImage[] {
  if (!productId) return [];
  const slots = mockProductImages.get(productId);
  if (!slots) return [];
  return [...slots.values()].sort((a, b) => a.position - b.position || a.slot - b.slot);
}

function setMockProductImage(productId: string | undefined, slot: number, sourcePath: string): string {
  if (!productId) throw new Error('productId is required');
  if (!Number.isInteger(slot) || slot < 1 || slot > 5) {
    throw new Error('slot must be between 1 and 5');
  }
  const slots = mockProductImages.get(productId) ?? new Map<number, MockProductImage>();
  const existing = slots.get(slot);
  const hash = mockImageHash(`${productId}:${slot}:${sourcePath}`);
  const position = existing?.position ?? listMockProductImages(productId).length;
  slots.set(slot, { slot, hash, position });
  mockProductImages.set(productId, slots);
  return hash;
}

function clearMockProductImage(productId: string | undefined, slot: number): void {
  if (!productId) return;
  mockProductImages.get(productId)?.delete(slot);
}

const catalogHandlers: Record<string, MockHandler> = {

  // ═══════════════════════════════════════════════════════════════
  // PRODUCTS
  // ═══════════════════════════════════════════════════════════════

  'list_products': () => MOCK_PRODUCTS,
  'list_products_scoped': () => MOCK_PRODUCTS,
  // Real mutations, not stubs: the preview must reflect an add/edit/delete or it
  // teaches the wrong thing about the screen driving it.
  // The product and category mutators live in the factory below, not here: each
  // calls the injected `unwrapArgs`, which module-level code has no access to —
  // the same constraint the tax mutators already document.

  // ADR #37 D3: fire-and-forget popularity search signal.
  'record_product_search_scoped': () => null,

  // ADR #38 D3: browser opening — dev-mock keeps window.open fallback
  // client-side; the real backend performs the open in production.
  'open_product_images_scoped': () => null,
  // The tablet door (apps/mobile-tauri registers this, not the scoped twin).
  // Both are answered here because the browser dev preview has no shell to
  // switch on -- applyScopedAliases() only mirrors UNSCOPED -> _scoped, so this
  // direction needs an explicit key (the same reason the scanner trio keeps its
  // unscoped entries: see the T21 note in scripts/ipc-parity-allowlist.json).
  'open_product_images': () => null,

  // Round 20 (DEV-MOCK-PRODUCT-IMAGE-NULL-01): product image assignment
  // (spec 0046b; api/products.ts:250-275, EditProductModal.tsx:72,114,144). No base
  // or handler existed, so list resolved null (asArray hid it as "no images") and
  // set/clear resolved null — a save that never happened in the preview. State is
  // module-level and keyed by product id; slot 1..=5, each slot one assignment.
  'products_list_images_scoped': (raw) => {
    const { productId } = (raw as { productId?: string }) ?? {};
    return listMockProductImages(productId);
  },
  'products_set_image_scoped': (raw) => {
    const { productId, slot, sourcePath } = (raw as { productId?: string; slot?: number; sourcePath?: string }) ?? {};
    return setMockProductImage(productId, Number(slot), sourcePath ?? '');
  },
  'products_clear_image_scoped': (raw) => {
    const { productId, slot } = (raw as { productId?: string; slot?: number }) ?? {};
    clearMockProductImage(productId, Number(slot));
    return null;
  },

  'lookup_product_by_sku': (args) => {
    const { sku } = args as { sku: string };
    return MOCK_PRODUCTS.find(p => p.sku === sku) ?? null;
  },
  'lookup_product_by_sku_scoped': (args) => {
    const { sku } = args as { sku: string };
    return MOCK_PRODUCTS.find(p => p.sku === sku) ?? null;
  },
  'lookup_by_barcode_scoped': (args) => {
    const { barcode } = args as { barcode: string };
    return MOCK_PRODUCTS.find(p => p.barcode === barcode) ?? null;
  },

  'get_product_track_serial': () => false,
  'get_product_track_serial_scoped': () => false,
  'get_product_track_serial_batch': (args) => {
    const { skus } = args as { skus: string[] };
    return (skus ?? []).map((sku) => ({ sku, track_serial: false }));
  },
  'get_product_track_serial_batch_scoped': (args) => {
    const { skus } = args as { skus: string[] };
    return (skus ?? []).map((sku) => ({ sku, track_serial: false }));
  },

  'list_product_variants': () => [],
  'get_product_variant': () => null,
  'create_product_variant': () => ({ sku: 'VAR-NEW' }),
  'update_product_variant': () => ({ sku: 'VAR-UPD' }),
  'delete_product_variant': () => null,
  'list_product_variants_scoped': () => [],
  'get_product_variant_scoped': () => null,
  'create_product_variant_scoped': () => ({ sku: 'VAR-NEW' }),
  'update_product_variant_scoped': () => ({ sku: 'VAR-UPD' }),
  'delete_product_variant_scoped': () => null,

  // ═══════════════════════════════════════════════════════════════
  // CATEGORIES
  // ═══════════════════════════════════════════════════════════════

  'list_categories': () => MOCK_CATEGORIES,
  'list_categories_scoped': () => MOCK_CATEGORIES,

  // ═══════════════════════════════════════════════════════════════
  // CURRENCY
  // ═══════════════════════════════════════════════════════════════

  'currency_info': () => ({ code: 'IDR', exponent: 0 }),
  'list_currencies': () => MOCK_CURRENCIES,
  'list_currencies_scoped': () => MOCK_CURRENCIES,
  'get_default_currency': () => 'IDR',
  'set_default_currency': () => null,
  'get_default_currency_scoped': () => 'IDR',
  'set_default_currency_scoped': () => null,
  'list_exchange_rates': () => [
    { id: 'rate-1', from_currency: 'USD', to_currency: 'IDR', rate_millionths: 1_6000000, source: 'manual', effective_date: '2026-08-01', created_at: new Date().toISOString() },
  ],
  'list_exchange_rates_scoped': () => [
    { id: 'rate-1', from_currency: 'USD', to_currency: 'IDR', rate_millionths: 1_6000000, source: 'manual', effective_date: '2026-08-01', created_at: new Date().toISOString() },
  ],
  'list_latest_exchange_rates_scoped': () => [
    { id: 'rate-1', from_currency: 'USD', to_currency: 'IDR', rate_millionths: 1_6000000, source: 'manual', effective_date: '2026-08-01', created_at: new Date().toISOString() },
  ],
  'create_exchange_rate': () => null,
  'create_exchange_rate_scoped': () => null,
  'delete_exchange_rate': () => null,
  'delete_exchange_rate_scoped': () => null,
  'get_latest_exchange_rate_scoped': () => ({ id: 'rate-1', from_currency: 'USD', to_currency: 'IDR', rate_millionths: 1_6000000, source: 'manual', effective_date: '2026-08-01', created_at: new Date().toISOString() }),

  // ═══════════════════════════════════════════════════════════════
  // TAX
  // ═══════════════════════════════════════════════════════════════

  'compute_cart_tax_scoped': () => ({ taxMinor: 0, hasExclusive: false }),
  'list_tax_rates_scoped': listMockTaxRates,
  // E1-5: the batch rounding-mode read. The mock tenant's rate rows
  // carry no statutory directive, so every id reads null — exactly the
  // core ''-column semantics (null = the store preference applies,
  // never a claimed directive).
  'list_tax_rate_rounding_modes_scoped': (raw) => {
    const { rateIds } = (raw as { rateIds?: string[] }) ?? {};
    const out: Record<string, null> = {};
    for (const id of Array.isArray(rateIds) ? rateIds : []) out[id] = null;
    return out;
  },

  'get_tax_rate_dependency_counts_scoped': () => ({ products: 0, categories: 0, sale_lines: 0 }),
  'list_category_tax_rates_scoped': () => [],
  'set_category_tax_rates_scoped': () => null,
};

/**
 * Build the catalog handler map with the entry router's unwrapper bound in.
 *
 * The three tax mutators cannot sit in the module-level map above: each calls
 * the injected unwrapper, which module-level code has no access to. They are
 * bound here instead, over the shared map.
 */
export function createCatalogHandlers(deps: CatalogDeps): Record<string, MockHandler> {
  return {
    ...catalogHandlers,
    // Real mutations, not the stubs these used to be: the preview must reflect an
    // add/edit/delete or it teaches the wrong thing about the screen driving it.
    // The in-memory arrays above are the single source, so a change persists for
    // the life of the page and resets on reload.
    'create_product': (args) => createMockProduct(deps.unwrapArgs, args),
    'create_product_scoped': (args) => createMockProduct(deps.unwrapArgs, args),
    'update_product': (args) => updateMockProduct(deps.unwrapArgs, args),
    'update_product_scoped': (args) => updateMockProduct(deps.unwrapArgs, args),
    'delete_product': (args) => deleteMockProduct(deps.unwrapArgs, args),
    'delete_product_scoped': (args) => deleteMockProduct(deps.unwrapArgs, args),
    'create_category': (args) => createMockCategory(deps.unwrapArgs, args),
    'update_category': (args) => updateMockCategory(deps.unwrapArgs, args),
    'delete_category': (args) => deleteMockCategory(deps.unwrapArgs, args),
    'create_tax_rate_scoped': (args) => createMockTaxRate(deps.unwrapArgs, args),
    'update_tax_rate_scoped': (args) => updateMockTaxRate(deps.unwrapArgs, args),
    'delete_tax_rate_scoped': (args) => deleteMockTaxRate(deps.unwrapArgs, args),
    'get_recipe_scoped': (raw) => {
      const { parentProductId } = (raw as { parentProductId?: string }) ?? {};
      if (!parentProductId) return [];
      return MOCK_RECIPES
        .filter((r) => r.parentProductId === parentProductId)
        .map((r) => {
          const ing = MOCK_PRODUCTS.find((p) => p.sku === r.ingredientProductId || (p as { id?: string }).id === r.ingredientProductId);
          return {
            id: r.id,
            parentProductId: r.parentProductId,
            ingredientProductId: r.ingredientProductId,
            ingredientSku: ing?.sku ?? r.ingredientProductId,
            ingredientName: ing?.name ?? 'Unknown Ingredient',
            quantityRequired: r.quantityRequired,
            unit: r.unit,
            costMinor: ing?.cost_minor ?? 0,
          };
        });
    },
    'set_recipe_scoped': (raw) => {
      const args = deps.unwrapArgs<{ parentProductId: string; ingredients: Array<{ ingredientProductId: string; quantityRequired: number; unit: string }> }>(raw);
      const { parentProductId, ingredients } = args;
      for (let i = MOCK_RECIPES.length - 1; i >= 0; i--) {
        const item = MOCK_RECIPES[i];
        if (item && item.parentProductId === parentProductId) {
          MOCK_RECIPES.splice(i, 1);
        }
      }
      const created = (ingredients ?? []).map((ing, idx) => {
        const row = {
          id: `mock-rec-${Date.now()}-${idx}`,
          parentProductId,
          ingredientProductId: ing.ingredientProductId,
          quantityRequired: ing.quantityRequired,
          unit: ing.unit || 'pcs',
        };
        MOCK_RECIPES.push(row);
        return row;
      });
      return created.map((r) => {
        const ing = MOCK_PRODUCTS.find((p) => p.sku === r.ingredientProductId || (p as { id?: string }).id === r.ingredientProductId);
        return {
          id: r.id,
          parentProductId: r.parentProductId,
          ingredientProductId: r.ingredientProductId,
          ingredientSku: ing?.sku ?? r.ingredientProductId,
          ingredientName: ing?.name ?? 'Unknown Ingredient',
          quantityRequired: r.quantityRequired,
          unit: r.unit,
          costMinor: ing?.cost_minor ?? 0,
        };
      });
    },
    'delete_recipe_scoped': (raw) => {
      const { parentProductId } = (raw as { parentProductId?: string }) ?? {};
      let count = 0;
      for (let i = MOCK_RECIPES.length - 1; i >= 0; i--) {
        const item = MOCK_RECIPES[i];
        if (item && item.parentProductId === parentProductId) {
          MOCK_RECIPES.splice(i, 1);
          count++;
        }
      }
      return count;
    },
  };
}

interface MockRecipeItem {
  id: string;
  parentProductId: string;
  ingredientProductId: string;
  quantityRequired: number;
  unit: string;
}

const MOCK_RECIPES: MockRecipeItem[] = [];
