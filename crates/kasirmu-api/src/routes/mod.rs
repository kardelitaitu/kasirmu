pub mod categories;
pub mod exchange_rates;
pub mod health;
pub mod images;
/// ADR-87 D1 list machinery shared by the sales/refunds lists.
pub mod integration_list;
/// ADR-87 D2 stock snapshot.
pub mod inventory;
pub mod memos;
pub mod plans;
pub mod products;
pub mod refunds;
/// ADR-87 D3 daily summary (local-only, SCOPE_LOCAL).
pub mod reports;
pub mod sales;
pub mod settings;
pub mod tax_rates;
pub mod terminals;
pub mod tokens;
pub mod topology;
pub mod users;
pub mod validate;
/// ADR-87 D6/D7 handler gate for grantable master-data writes.
pub mod write_auth;
