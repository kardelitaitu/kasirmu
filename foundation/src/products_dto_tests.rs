//! Tests for the product wire DTOs — sibling test file per AGENTS.md,
//! wired from `products_dto.rs`.
//!
//! The contract under test is `ProductDto::into_catalog_item`: the
//! `product_type` string is the only discriminator the catalog views get,
//! so a misrouted arm shows a dish as a stocked retail item (or hides a
//! service behind stock semantics), and the serialised shape must keep
//! the `catalog_kind` tag beside the flattened product fields the
//! front-end reads.

use super::*;

fn product(product_type: &str) -> ProductDto {
    ProductDto {
        id: "prod-1".into(),
        sku: "SKU-1".into(),
        name: "Nasi Goreng".into(),
        category: Some("Mains".into()),
        price: MoneyDto {
            minor_units: 25_000,
            currency: "IDR".into(),
        },
        barcode: None,
        in_stock: true,
        stock_qty: Some(7),
        tax_rate_ids: vec![],
        created_at: "2026-01-02T03:04:05Z".into(),
        price_updated_at: "2026-01-02T03:04:05Z".into(),
        product_type: product_type.into(),
        cost_minor: 12_000,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
        popularity_score: 0.0,
        image_hash: None,
        images: None,
    }
}

#[test]
fn restaurant_and_service_types_route_to_their_catalog_kinds() {
    match product("restaurant").into_catalog_item() {
        CatalogItemDto::Restaurant(item) => assert_eq!(item.product.sku, "SKU-1"),
        other => panic!("restaurant must route to Restaurant, got {other:?}"),
    }
    match product("service").into_catalog_item() {
        CatalogItemDto::Service(item) => assert_eq!(item.product.sku, "SKU-1"),
        other => panic!("service must route to Service, got {other:?}"),
    }
}

#[test]
fn retail_and_unrecognised_types_fall_back_to_retail() {
    // The fallback is the safe default for legacy rows: an unknown or
    // empty product_type is a stocked retail item, never a dish/service
    // the kitchen or booking views would claim.
    for product_type in ["retail", "", "RESTAURANT", "bundle"] {
        match product(product_type).into_catalog_item() {
            CatalogItemDto::Retail(item) => assert_eq!(item.product.sku, "SKU-1"),
            other => panic!("{product_type:?} must fall back to Retail, got {other:?}"),
        }
    }
}

#[test]
fn catalog_item_serialises_tag_beside_flattened_product_fields() {
    let json = serde_json::to_value(product("restaurant").into_catalog_item()).unwrap();
    assert_eq!(json["catalog_kind"], "restaurant", "{json}");
    assert_eq!(json["sku"], "SKU-1", "product fields flatten: {json}");
    assert!(
        json.get("product").is_none(),
        "no nested product wrapper on the wire: {json}"
    );
    // images: None is omitted, not null (skip_serializing_if).
    assert!(json.get("images").is_none(), "{json}");
}
