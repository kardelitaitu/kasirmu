//! Product CRUD commands.
//!
//! `run_product` dispatches the clap product actions onto the `Store`
//! facade; create/update parse the currency code and build `Money`
//! values (i64 minor units) before writing.

use std::str::FromStr;

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::db::Store;
use kasirmu_core::{CoreError, Currency, Money, ProductType, format_minor};

use crate::cli::{ProductAction, ProductArgs};
use crate::commands::format_money_with_code;
use crate::error::CliError;

/// Parse a `--product-type` spelling into the shared [`ProductType`].
///
/// The three accepted words are the ones [`ProductType::as_str`] stores and
/// [`ProductType::parse_str`] reads back (`retail`, `restaurant`, `service`).
/// Anything else is refused with a validation error that names all three
/// instead of being written to `products.product_type` and silently read
/// back as `retail` by `parse_stored_or_default`.
pub(crate) fn parse_product_type(raw: &str) -> std::result::Result<ProductType, CliError> {
    ProductType::parse_str(raw).ok_or_else(|| CliError::Validation {
        field: "product_type",
        message: format!(
            "invalid product type '{raw}'; expected one of: retail, restaurant, service"
        ),
    })
}

/// Dispatch a product subcommand.
pub(crate) fn run_product(conn: &Connection, args: ProductArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        ProductAction::List { limit, offset } => run_product_list(&store, limit, offset),
        ProductAction::Get { sku } => run_product_get(&store, &sku),
        ProductAction::Create {
            sku,
            name,
            price,
            currency,
            category_id,
            barcode,
            product_type,
        } => {
            // CLI-PRODUCT-CREATE-CURRENCY-DEFAULT-01: `--currency` used to
            // carry a clap `default_value = "USD"`, so a product created in an
            // IDR store was silently priced in USD at the same minor units —
            // a 100x (or 1000x for KWD) wrong amount, and the same
            // re-denomination the update lane refused. Omitted now resolves
            // from the store's `currency.default`, falling back to USD when
            // the setting is unset or unparseable.
            let currency = match currency {
                Some(code) => code,
                None => resolve_default_currency(conn)?,
            };
            run_product_create(
                &store,
                &sku,
                &name,
                price,
                &currency,
                category_id.as_deref(),
                barcode.as_deref(),
                product_type.as_deref(),
            )
        }
        ProductAction::Update {
            sku,
            name,
            price,
            currency,
            category_id,
            barcode,
            product_type,
        } => run_product_update(
            &store,
            &sku,
            &name,
            price,
            currency.as_deref(),
            category_id.as_deref(),
            barcode.as_deref(),
            product_type.as_deref(),
        ),
        ProductAction::Delete { sku } => run_product_delete(&store, &sku),
    }
}

/// Resolve the currency a new product should carry when `--currency` is omitted.
///
/// Reads the store's `currency.default` through the typed settings getter (so
/// a legacy `store.default_currency` row still answers) and normalises it to
/// the canonical uppercase code. An unset or unparseable value falls back to
/// the historical `USD`, matching `Store::create_customer`.
fn resolve_default_currency(conn: &Connection) -> Result<String> {
    let configured = kasirmu_core::Settings::get_default_currency(conn)?;
    match configured {
        Some(code) => match code.trim().parse::<Currency>() {
            Ok(parsed) => Ok(parsed.to_string()),
            Err(_) => Ok("USD".to_owned()),
        },
        None => Ok("USD".to_owned()),
    }
}

/// List all products.
pub(crate) fn run_product_list(
    store: &Store<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<()> {
    let (limit, offset) = crate::commands::page_bounds(limit, offset)?;
    // Probe one extra row so a full page can say it was cut, without a
    // second COUNT query. `limit < 0` keeps the unpaged default.
    let probe = if limit < 0 { -1 } else { limit + 1 };
    let mut rows = store
        .list_products_bounded(probe, offset)
        .context("listing products")?;
    let truncated = limit >= 0 && rows.len() as i64 > limit;
    if truncated {
        rows.truncate(limit as usize);
        crate::output::status_line(format_args!(
            "truncated to {limit} row(s); pass --offset {} to continue",
            offset + limit
        ));
    }

    let products = rows;

    if crate::output::is_json() {
        crate::output::json(&products)?;
        return Ok(());
    }

    if products.is_empty() {
        println!("No products found.");
        return Ok(());
    }

    println!("{:<12} {:<24} {:>14}  Stock", "SKU", "Name", "Price");
    println!("{:-<12} {:-<24} {:->14}  {:-}", "", "", "", "");

    for p in &products {
        let price_str =
            format_money_with_code(p.product.price.minor_units, p.product.price.currency);
        let stock_str = match p.stock_qty {
            Some(q) => q.to_string(),
            None => "-".into(),
        };
        println!(
            "{:<12} {:<24} {:>14}  {}",
            p.product.sku.as_str(),
            p.product.name,
            price_str,
            stock_str,
        );
    }

    Ok(())
}

/// Print one product.
pub(crate) fn run_product_get(store: &Store<'_>, sku: &str) -> Result<()> {
    match store.get_product(sku).context("looking up product")? {
        Some(p) => {
            if crate::output::is_json() {
                crate::output::json(&p)?;
                return Ok(());
            }
            let price_str = format!(
                "{} {}",
                format_minor(p.product.price.minor_units, p.product.price.currency),
                std::str::from_utf8(&p.product.price.currency.0).unwrap_or("???"),
            );
            println!("SKU:          {}", p.product.sku.as_str());
            println!("Name:         {}", p.product.name);
            println!("Price:        {price_str}");
            println!(
                "Category:     {}",
                p.category_name.as_deref().unwrap_or("(none)")
            );
            println!(
                "Barcode:      {}",
                p.product
                    .barcode
                    .as_ref()
                    .map(|b| b.as_str())
                    .unwrap_or("(none)")
            );
            println!("Type:         {}", p.product.product_type.as_str());
            match p.stock_qty {
                Some(q) => println!("Stock:        {q}"),
                None => println!("Stock:        (no inventory)"),
            }
            println!("ID:           {}", p.product.id);
            println!("Created:      {}", p.product.created_at);
            println!("Updated:      {}", p.product.updated_at);
        }
        None => {
            return Err(CliError::not_found("product", sku).into());
        }
    }
    Ok(())
}

/// Create a product.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_product_create(
    store: &Store<'_>,
    sku: &str,
    name: &str,
    price_minor: i64,
    currency_code: &str,
    category_id: Option<&str>,
    barcode: Option<&str>,
    product_type: Option<&str>,
) -> Result<()> {
    let currency = Currency::from_str(currency_code).map_err(|_| CliError::Validation {
        field: "currency",
        message: format!("invalid currency code: {currency_code}"),
    })?;
    let money = Money {
        minor_units: price_minor,
        currency,
    };

    // CLI-PRODUCT-CREATE-CATEGORY-BARCODE-01: `create` rejected
    // `--category-id` / `--barcode` as unknown flags while `update` accepted
    // them and the README promised category and barcode in product CRUD, so a
    // new product had to be created bare and edited in a second command. An
    // empty string is the same clear/no-value spelling `update` uses, which
    // for a create means "leave unset".
    let category = category_id.filter(|id| !id.is_empty());
    let barcode = barcode.filter(|b| !b.is_empty());
    // CLI-PRODUCT-TYPE-01: `products.product_type` decides whether the product
    // tracks finished-goods stock and whether the KDS/recipe lanes treat it as
    // a menu item. The CLI had no way to set it: `create` always wrote the
    // core default `retail` and `update` passed `None` (leave alone), so every
    // product an operator created was retail even when they had chosen a
    // restaurant or service preset. Validate here because the core parser
    // falls back to `retail` with a warning instead of refusing.
    let product_type = match product_type.filter(|t| !t.is_empty()) {
        Some(raw) => Some(parse_product_type(raw)?.as_str()),
        None => None,
    };
    let product = store
        .create_product(sku, name, money, category, barcode, 0, product_type)
        .map_err(|e| CliError::from_core(&e))?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "sku": product.sku.as_str(),
        "name": product.name,
    }))? {
        println!(
            "Created product: {} ({})",
            product.name,
            product.sku.as_str()
        );
    }
    Ok(())
}

/// Update a product.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_product_update(
    store: &Store<'_>,
    sku: &str,
    name: &str,
    price_minor: i64,
    currency_code: Option<&str>,
    category_id: Option<&str>,
    barcode: Option<&str>,
    product_type: Option<&str>,
) -> Result<()> {
    // Treat empty strings passed via --category-id or --barcode as None
    // so the caller can clear a previously-set value — but ONLY when the
    // flag is present. An OMITTED flag (`None`) means "leave alone": the
    // retired code collapsed omitted and empty to `None` here, and
    // `Store::update_product` writes its `Option` straight into the
    // UPDATE as SQL NULL, so a plain `kasir product update SKU Name Price`
    // wiped the product's category and barcode. Resolve an omitted flag
    // from the current row so the UPDATE rewrites the same value.
    let current = store
        .get_product(sku)
        .context("looking up product before update")?;

    // CLI-PRODUCT-UPDATE-CURRENCY-01: an omitted `--currency` means "leave it
    // alone", the same rule the category and barcode flags obey. The clap
    // default ("USD") re-denominated every non-USD product on a plain edit —
    // 15000 IDR became 15000 USD — and the money unit is the field no warning
    // can undo. With the flag present, the explicit value wins.
    let currency = match currency_code {
        Some(code) => Currency::from_str(code).map_err(|_| CliError::Validation {
            field: "currency",
            message: format!("invalid currency code: {code}"),
        })?,
        None => match current.as_ref() {
            Some(p) => p.product.price.currency,
            None => return Err(CliError::not_found("product", sku).into()),
        },
    };
    let money = Money {
        minor_units: price_minor,
        currency,
    };
    let cat = match category_id {
        Some("") => None,
        Some(id) => Some(id),
        None => current
            .as_ref()
            .and_then(|p| p.product.category_id.as_deref()),
    };
    let bar = match barcode {
        Some("") => None,
        Some(b) => Some(b),
        None => current
            .as_ref()
            .and_then(|p| p.product.barcode.as_ref().map(|b| b.as_str())),
    };
    // CLI-PRODUCT-TYPE-01: an omitted flag means "leave alone" — `update_product`
    // COALESCEs `None` against the stored column. An explicit value must be one
    // of the three stored spellings. Empty is the clear/no-value spelling only
    // for category/barcode, not for the type column, which is NOT NULL; treat it
    // as omitted rather than writing an invalid empty string.
    let ptype = match product_type {
        Some("") | None => None,
        Some(raw) => Some(parse_product_type(raw)?.as_str().to_owned()),
    };

    let product = store
        .update_product(sku, name, money, cat, bar, ptype.as_deref(), None)
        .map_err(|e| match &e {
            CoreError::NotFound { .. } => CliError::not_found("product", sku),
            // CLI-PRODUCT-UPDATE-CONFLICT-CASE-01: a duplicate barcode (or SKU)
            // on `update` used to print the core Display spelling
            // `conflict: product already exists (…)`, while `product create`
            // printed `Conflict: …`. Same condition, one casing now.
            _ => CliError::from_core(&e),
        })?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "sku": product.sku.as_str(),
        "name": product.name,
    }))? {
        println!(
            "Updated product: {} ({})",
            product.name,
            product.sku.as_str()
        );
    }
    Ok(())
}

/// Delete a product.
pub(crate) fn run_product_delete(store: &Store<'_>, sku: &str) -> Result<()> {
    store.delete_product(sku).map_err(|e| match &e {
        CoreError::NotFound { .. } => CliError::not_found("product", sku),
        _ => CliError::from_core(&e),
    })?;

    if !crate::output::mutation(serde_json::json!({"ok": true, "sku": sku}))? {
        println!("Deleted product: {sku}");
    }
    Ok(())
}
