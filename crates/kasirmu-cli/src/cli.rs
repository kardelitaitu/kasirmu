/*
last audited 25-07-26 by RSA-Agent (kasirmu-cli slice B: verified)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: clean — clap definitions / error taxonomy / deny(unsafe_code) crate root
next: none | perf: N/A

CORRECTED 2026-12-10 (SC-2): the `lint: CLEAN` line above graded a slice that never
looked at this file's docs. `#![allow(missing_docs)]` was hiding 25 §6.1 violations
across the public clap surface below (11 structs, 7 enums, 7 fields — rustdoc exit 101
under `-D warnings`). The surface is now documented and the allow is replaced by
`#![deny(missing_docs)]`, so the grading is done by the compiler from here on.
*/
#![deny(missing_docs)]
//! `kasir` — kasir.mu command-line tool.
//!
//! Subcommands:
//! - `kasir migrate` — apply pending SQL migrations
//! - `kasir init-db` — seed the database with default settings + feature preset
//! - `kasir product list` — list all products
//! - `kasir product get <sku>` — show a product by SKU
//! - `kasir product create <sku> <name> <price>` — create a new product
//! - `kasir product update <sku> <name> <price>` — update an existing product
//! - `kasir product delete <sku>` — delete a product
//! - `kasir backup` — snapshot the local SQLite store (scaffold)
//! - `kasir export` — write a CSV report (scaffold)

use clap::{Args, Parser, Subcommand};

use crate::output::OutputFormat;

/// kasir.mu command-line tool.
#[derive(Debug, Parser)]
#[command(
    name = "kasir",
    version,
    about = "kasir.mu maintenance and migration CLI"
)]
pub struct Cli {
    /// Path to the SQLite database (default: ./var/kasir.db).
    #[arg(short, long, global = true, default_value = "var/kasir.db")]
    pub db: String,

    /// Output format: `text` (default) or `json`. In JSON mode stdout carries
    /// one JSON document and diagnostics stay on stderr.
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Suppress status and progress lines on stderr. Data and errors are
    /// never suppressed.
    #[arg(long, global = true)]
    pub quiet: bool,

    /// Subcommand to run. When omitted, clap prints usage and exits.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Arguments for `migrate`.
#[derive(Debug, Args)]
pub struct MigrateArgs {
    /// Report pending migrations without writing. Opens the file read-only
    /// and never creates it; exits 1 when a migration is pending.
    #[arg(long)]
    pub check: bool,
}

/// Arguments for the `db` diagnostics family.
#[derive(Debug, Args)]
pub struct DbArgs {
    /// Diagnostics action to run.
    #[command(subcommand)]
    pub action: DbAction,
}

/// Action taken by `kasir db`.
#[derive(Debug, Subcommand)]
pub enum DbAction {
    /// Report path, size, WAL size, journal mode and migration state.
    Status,
    /// Run SQLite integrity and foreign-key checks.
    Check {
        /// Use `PRAGMA quick_check` instead of the full `integrity_check`.
        #[arg(long)]
        quick: bool,
    },
    /// Reclaim free pages. Dry-run unless `--confirm` is passed.
    Vacuum {
        /// Actually run `VACUUM` and truncate the WAL.
        #[arg(long)]
        confirm: bool,
    },
}

/// Top-level subcommand tree of the `kasir` binary.
#[derive(Subcommand)]
pub enum Command {
    /// Apply pending SQL migrations to the database.
    Migrate(MigrateArgs),
    /// Inspect database health: status, integrity checks and vacuum.
    Db(DbArgs),
    /// Seed the database with default settings and feature flags.
    InitDb(InitDbArgs),
    /// Manage products (list, get, create, update, delete).
    Product(ProductArgs),
    /// Snapshot the local SQLite store to a backup file.
    Backup {
        /// Destination path for the backup file.
        #[arg(short, long)]
        output: String,
        /// Reopen the written snapshot read-only and run the integrity check.
        #[arg(long)]
        verify: bool,
    },
    /// Write a CSV report (today by default, or an inclusive date window).
    ExportCsv {
        /// Report kind (`daily-summary` or `sales-by-hour`).
        kind: String,
        /// First day of the window, inclusive (`YYYY-MM-DD`); requires --to.
        #[arg(long)]
        from: Option<String>,
        /// Last day of the window, inclusive (`YYYY-MM-DD`); requires --from.
        #[arg(long)]
        to: Option<String>,
        /// Write the report to this file instead of stdout.
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Manage categories (list, get, create, delete).
    Category(CategoryArgs),
    /// Manage inventory (get, adjust).
    Inventory(InventoryArgs),
    /// Manage sales (list, get, update-status).
    Sale(SaleArgs),
    /// Manage customers (list, get, create).
    Customer(CustomerArgs),
    /// Manage users (list, get, create, update, set-pin).
    User(UserArgs),
    /// Read and edit store settings (list, get, set).
    Settings(SettingsArgs),
    /// Read the audit log (list, with window and actor filters).
    Audit(AuditArgs),
    /// Restore the database from a backup file.
    Restore {
        /// Path to the backup file.
        #[arg(short, long)]
        input: String,
    },
    /// Export data to an encrypted .kasirpkg file (also accepts legacy .ozpkg files).
    Export {
        /// Output file path.
        #[arg(short, long)]
        output: String,
        /// Data types to include (comma-separated: products,categories,sales,customers,users,settings).
        #[arg(short, long, default_value = "all")]
        types: String,
        /// Encryption password.
        #[arg(short, long)]
        password: String,
    },
    /// Import data from an encrypted .kasirpkg file (also accepts legacy .ozpkg files).
    Import {
        /// Input .kasirpkg file path.
        #[arg(short, long)]
        input: String,
        /// Decryption password.
        #[arg(short, long)]
        password: String,
        /// Dry-run mode: show what would be imported without writing.
        #[arg(long)]
        dry_run: bool,
        /// Explicitly allow the package to create a new Owner account or
        /// move an existing account into an owner-equivalent role.
        #[arg(long)]
        allow_owner_import: bool,
    },
    /// Seed demo data for analytics and report development.
    SeedDemo(SeedDemoArgs),
    /// Report (default) or delete (--confirm) credential-key rows in the settings delta ledger.
    #[command(long_about = crate::commands::credential_deltas::LONG_HELP.as_str())]
    CredentialDeltas(CredentialDeltasArgs),
    /// Report (read-only) where stock_summary disagrees with the stock_movements ledger.
    #[command(long_about = crate::commands::stock_variance::LONG_HELP)]
    StockVariance(StockVarianceArgs),
    /// Print a shell completion script to stdout.
    Completions {
        /// Shell to generate for: bash, zsh, fish, powershell or elvish.
        shell: String,
    },
    /// Print the roff man page to stdout.
    Man,
    /// Window reports (per-product margin).
    Report(ReportArgs),
    /// Rotate the per-install at-rest key and re-encrypt every row sealed under it.
    #[command(long_about = crate::commands::rekey::LONG_HELP.as_str())]
    Rekey(RekeyArgs),
}

// Hand-written Debug: Export/Import carry the package encryption password.
// A derived Debug would print the secret into any log or panic that
// formats the parsed command, so only the variant name is shown.
impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let variant = match self {
            Self::Migrate(..) => "Migrate",
            Self::Db(..) => "Db",
            Self::InitDb(..) => "InitDb",
            Self::Product(..) => "Product",
            Self::Backup { .. } => "Backup",
            Self::ExportCsv { .. } => "ExportCsv",
            Self::Category(..) => "Category",
            Self::Inventory(..) => "Inventory",
            Self::Sale(..) => "Sale",
            Self::Customer(..) => "Customer",
            Self::User(..) => "User",
            Self::Settings(..) => "Settings",
            Self::Audit(..) => "Audit",
            Self::Restore { .. } => "Restore",
            Self::Export { .. } => "Export",
            Self::Import { .. } => "Import",
            Self::SeedDemo(..) => "SeedDemo",
            Self::CredentialDeltas(..) => "CredentialDeltas",
            Self::StockVariance(..) => "StockVariance",
            Self::Completions { .. } => "Completions",
            Self::Man => "Man",
            Self::Report(..) => "Report",
            Self::Rekey(..) => "Rekey",
        };
        f.write_str(variant)
    }
}

/// Arguments for `seed-demo` — which preset's demo data to generate.
#[derive(Debug, Args)]
pub struct SeedDemoArgs {
    /// Seed retail POS data (store-pos).
    #[arg(long)]
    pub retail: bool,
    /// Seed restaurant POS data (restaurant-pos).
    #[arg(long)]
    pub restaurant: bool,
    /// Seed both retail and restaurant data.
    #[arg(long)]
    pub all: bool,
    /// Number of days of history to generate (default: 90; 1..=3650).
    #[arg(long, default_value = "90")]
    pub days: u32,
}

/// Arguments for `credential-deltas` — report the ledger, or delete the matched rows.
#[derive(Debug, Args)]
pub struct CredentialDeltasArgs {
    /// Delete the matched ledger rows. Without this flag the command only reports.
    #[arg(long)]
    pub confirm: bool,
}

/// Arguments for `stock-variance` — narrow which summary/ledger pairs are reported.
#[derive(Debug, Args)]
pub struct StockVarianceArgs {
    /// Only report pairs whose absolute difference is at least this many units.
    /// 0 also reports consistent pairs (difference 0).
    ///
    /// `allow_negative_numbers` is required: without it a negative value such
    /// as `--min-difference -1` was rejected by clap at exit 2 as an
    /// unexpected argument, so the field-named validation refusal
    /// (`min_abs_difference must be >= 0`) was only reachable in the
    /// `--min-difference=-1` form (CLI-NEGATIVE-NUMERIC-ARG-01).
    #[arg(long, default_value = "1", allow_negative_numbers = true)]
    pub min_difference: i64,
    /// Maximum rows to return. The report's hard ceiling is 1000.
    ///
    /// `allow_negative_numbers` is required for the same reason as
    /// `min_difference`: `--limit -1` must reach the validation refusal
    /// naming the field, not clap's unexpected-argument error.
    #[arg(long, default_value = "100", allow_negative_numbers = true)]
    pub limit: i64,
}

/// Arguments for `rekey` — report by default, rotate the key on `--confirm`.
#[derive(Debug, Args)]
pub struct RekeyArgs {
    /// Perform the rotation. Without this flag the command only reports what is
    /// in scope and touches neither the keychain nor a row.
    #[arg(long)]
    pub confirm: bool,
}

/// Arguments for `init-db` — which feature preset to seed the database with.
#[derive(Debug, Args)]
pub struct InitDbArgs {
    /// Feature preset to apply (simple-retail, restaurant, full-store, cafe, franchise, custom).
    /// An unknown value is refused before anything is written.
    #[arg(long, default_value = "simple-retail")]
    pub preset: String,
}

/// Arguments for the `product` subcommand family.
#[derive(Debug, Args)]
pub struct ProductArgs {
    /// Product action to run.
    #[command(subcommand)]
    pub action: ProductAction,
}

/// Action taken by `kasir product`.
#[derive(Debug, Subcommand)]
pub enum ProductAction {
    /// List all products.
    List {
        /// Maximum rows to return (1..=1000). Omitted: every row.
        #[arg(long, allow_negative_numbers = true)]
        limit: Option<i64>,
        /// Rows to skip before returning (>= 0). Omitted: 0.
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<i64>,
    },
    /// Show a product by SKU.
    Get {
        /// Product SKU.
        sku: String,
    },
    /// Create a new product.
    Create {
        /// Unique product SKU.
        sku: String,
        /// Display name.
        name: String,
        /// Price in minor units (e.g. 350 for $3.50).
        ///
        /// `allow_negative_numbers` lets `-5` reach the field validation and
        /// produce the field-named `price must be >= 0` refusal instead of
        /// clap's "unexpected argument '-5'" exit 2 (CLI-NEGATIVE-NUMERIC-ARG-01).
        #[arg(allow_negative_numbers = true)]
        price: i64,
        /// ISO-4217 currency code (omitted: the store's currency.default,
        /// falling back to USD when that setting is unset). An omitted flag
        /// no longer pins every product to USD in an IDR/KWD store
        /// (CLI-PRODUCT-CREATE-CURRENCY-DEFAULT-01).
        #[arg(long)]
        currency: Option<String>,
        /// Category id to assign (omitted: uncategorised).
        #[arg(long)]
        category_id: Option<String>,
        /// Barcode to assign (omitted: none).
        #[arg(long)]
        barcode: Option<String>,
        /// Product type: retail (tracks stock), restaurant (menu item), or
        /// service (no stock). Omitted: retail.
        #[arg(long)]
        product_type: Option<String>,
    },
    /// Update an existing product by SKU.
    Update {
        /// Product SKU to update.
        sku: String,
        /// New display name.
        name: String,
        /// New price in minor units.
        #[arg(allow_negative_numbers = true)]
        price: i64,
        /// ISO-4217 currency code (default: the product's current currency).
        /// Omitted means "leave alone" — a default of USD here re-denominated
        /// every non-USD product on a plain name/price edit.
        #[arg(long)]
        currency: Option<String>,
        /// New category id (or empty to clear).
        #[arg(long)]
        category_id: Option<String>,
        /// New barcode (or empty to clear).
        #[arg(long)]
        barcode: Option<String>,
        /// Product type: retail, restaurant, or service (omitted: leave alone).
        #[arg(long)]
        product_type: Option<String>,
    },
    /// Delete a product by SKU.
    Delete {
        /// Product SKU to delete.
        sku: String,
    },
}

/// Arguments for the `category` subcommand family.
#[derive(Debug, Args)]
pub struct CategoryArgs {
    /// Category action to run.
    #[command(subcommand)]
    pub action: CategoryAction,
}

/// Action taken by `kasir category`.
#[derive(Debug, Subcommand)]
pub enum CategoryAction {
    /// List all categories.
    List {
        /// Maximum rows to return (1..=1000). Omitted: every row.
        #[arg(long, allow_negative_numbers = true)]
        limit: Option<i64>,
        /// Rows to skip before returning (>= 0). Omitted: 0.
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<i64>,
    },
    /// Show a category by id.
    Get {
        /// Category id.
        id: String,
    },
    /// Create a new category.
    Create {
        /// Unique category id (e.g. "cat-drinks").
        id: String,
        /// Display name.
        name: String,
        /// Hex colour (e.g. "#06b6d4").
        colour: String,
    },
    /// Delete a category by id.
    Delete {
        /// Category id.
        id: String,
    },
}

/// Arguments for the `inventory` subcommand family.
#[derive(Debug, Args)]
pub struct InventoryArgs {
    /// Inventory action to run.
    #[command(subcommand)]
    pub action: InventoryAction,
}

/// Action taken by `kasir inventory`.
#[derive(Debug, Subcommand)]
pub enum InventoryAction {
    /// Show current stock for a product by SKU.
    Get {
        /// Product SKU.
        sku: String,
    },
    /// Adjust stock for a product by SKU (e.g. `+10` to restock, `-3` to sell).
    Adjust {
        /// Product SKU.
        sku: String,
        /// Signed delta (e.g. +10 or -3).
        ///
        /// `allow_hyphen_values` is required: without it clap parsed the
        /// documented `-3` as an unknown flag and exited 2 ("unexpected
        /// argument '-3' found … to pass '-3' as a value, use '--'"), so the
        /// primary use — a negative adjustment — only worked with a `--`
        /// separator the help never mentioned.
        #[arg(allow_hyphen_values = true)]
        delta: i64,
    },
}

/// Arguments for the `sale` subcommand family.
#[derive(Debug, Args)]
pub struct SaleArgs {
    /// Sale action to run.
    #[command(subcommand)]
    pub action: SaleAction,
}

/// Action taken by `kasir sale`.
#[derive(Debug, Subcommand)]
pub enum SaleAction {
    /// List sales (most recent first).
    List {
        /// Maximum rows to return (1..=1000). Omitted: every row.
        #[arg(long, allow_negative_numbers = true)]
        limit: Option<i64>,
        /// Rows to skip before returning (>= 0). Omitted: 0.
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<i64>,
    },
    /// Show a sale by id.
    Get {
        /// Sale UUID.
        id: String,
    },
    /// Transition a sale to a new status.
    UpdateStatus {
        /// Sale UUID.
        id: String,
        /// New status (pending, active, completed, voided).
        status: String,
    },
}

/// Arguments for the `customer` subcommand family.
#[derive(Debug, Args)]
pub struct CustomerArgs {
    /// Customer action to run.
    #[command(subcommand)]
    pub action: CustomerAction,
}

/// Action taken by `kasir customer`.
#[derive(Debug, Subcommand)]
pub enum CustomerAction {
    /// List all customers.
    List {
        /// Maximum rows to return (1..=1000). Omitted: every row.
        #[arg(long, allow_negative_numbers = true)]
        limit: Option<i64>,
        /// Rows to skip before returning (>= 0). Omitted: 0.
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<i64>,
    },
    /// Show a customer by id.
    Get {
        /// Customer id.
        id: String,
    },
    /// Create a new customer.
    Create {
        /// Display name.
        name: String,
        /// Email address.
        #[arg(long)]
        email: Option<String>,
        /// Phone number.
        #[arg(long)]
        phone: Option<String>,
        /// Free-form notes.
        #[arg(long)]
        notes: Option<String>,
    },
}

/// Arguments for the `user` subcommand family.
#[derive(Debug, Args)]
pub struct UserArgs {
    /// User action to run.
    #[command(subcommand)]
    pub action: UserAction,
}

/// Arguments for the `settings` subcommand family.
#[derive(Debug, Args)]
pub struct SettingsArgs {
    /// Settings action to run.
    #[command(subcommand)]
    pub action: SettingsAction,
}

/// Arguments for the `audit` subcommand family.
#[derive(Debug, Args)]
pub struct AuditArgs {
    /// Audit action to run.
    #[command(subcommand)]
    pub action: AuditAction,
}

/// Action taken by `kasir audit`.
#[derive(Debug, Subcommand)]
pub enum AuditAction {
    /// List audit entries, newest first.
    List {
        /// Maximum rows per page (1..=200, default 50).
        #[arg(long, allow_negative_numbers = true)]
        limit: Option<i64>,
        /// Rows to skip before returning (>= 0).
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<i64>,
        /// Only rows created at or after this RFC 3339 timestamp.
        #[arg(long)]
        since: Option<String>,
        /// Only rows created at or before this RFC 3339 timestamp.
        #[arg(long)]
        until: Option<String>,
        /// Only rows for this user id.
        #[arg(long)]
        actor: Option<String>,
        /// Match this text in action, target type/id or user id.
        #[arg(long)]
        action: Option<String>,
        /// Only `success` or `failure` rows.
        #[arg(long)]
        outcome: Option<String>,
    },
}

/// Action taken by `kasir settings`.
#[derive(Debug, Subcommand)]
pub enum SettingsAction {
    /// List every setting; credential and device-bound values are redacted.
    List,
    /// Show one setting.
    Get {
        /// Setting key (e.g. "store.name").
        key: String,
    },
    /// Set one editable setting.
    Set {
        /// Setting key (see the editable-key allow-list in the docs).
        key: String,
        /// New value.
        value: String,
    },
}

/// Action taken by `kasir user`.
#[derive(Subcommand)]
pub enum UserAction {
    /// List all users.
    List {
        /// Maximum rows to return (1..=1000). Omitted: every row.
        #[arg(long, allow_negative_numbers = true)]
        limit: Option<i64>,
        /// Rows to skip before returning (>= 0). Omitted: 0.
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<i64>,
    },
    /// Show a user by id.
    Get {
        /// User id.
        id: String,
    },
    /// Create a new user.
    Create {
        /// Login username.
        username: String,
        /// Hashed PIN/password.
        pin_hash: String,
        /// Display name shown on the POS UI.
        display_name: String,
        /// Role id (e.g. "role-owner", "role-staff").
        role_id: String,
    },
    /// Update a user's non-credential fields; omitted flags keep their value.
    Update {
        /// User id.
        id: String,
        /// New login username.
        #[arg(long)]
        username: Option<String>,
        /// New display name.
        #[arg(long = "display-name")]
        display_name: Option<String>,
        /// New role id.
        #[arg(long = "role")]
        role_id: Option<String>,
        /// New active flag (`--active true` or `--active false`).
        #[arg(long, value_name = "true|false")]
        active: Option<bool>,
    },
    /// Replace a user's PIN. The PIN is hashed before it reaches the store.
    SetPin {
        /// User id.
        id: String,
        /// New PIN (4-64 characters). Never echoed back.
        #[arg(long)]
        pin: String,
    },
}

// Hand-written Debug: Create carries a PIN hash and SetPin a raw PIN.
// A derived Debug would print the secret into any log or panic that
// formats the parsed command, so only the variant name is shown.
impl std::fmt::Debug for UserAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let variant = match self {
            Self::List { .. } => "List",
            Self::Get { .. } => "Get",
            Self::Create { .. } => "Create",
            Self::Update { .. } => "Update",
            Self::SetPin { .. } => "SetPin",
        };
        f.write_str(variant)
    }
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;

/// Arguments for `report` — a window report family.
#[derive(Debug, Args)]
pub struct ReportArgs {
    /// Which report to run.
    #[command(subcommand)]
    pub action: ReportAction,
}

/// The `report` subcommands.
#[derive(Debug, Subcommand)]
pub enum ReportAction {
    /// Per-product revenue, cost and margin for an inclusive date window.
    Margin {
        /// First day, `YYYY-MM-DD` (inclusive).
        #[arg(long)]
        from: String,
        /// Last day, `YYYY-MM-DD` (inclusive).
        #[arg(long)]
        to: String,
    },
}
