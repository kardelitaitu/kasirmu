use super::*;
use clap::{CommandFactory, Parser};

#[test]
fn cli_parse_migrate() {
    let cli = Cli::try_parse_from(["oz", "migrate"]).unwrap();
    assert!(matches!(cli.command, Some(Command::Migrate(_))));
}

#[test]
fn cli_parse_product_list() {
    let cli = Cli::try_parse_from(["oz", "product", "list"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Product(ProductArgs {
            action: ProductAction::List {
                limit: None,
                offset: None
            },
            ..
        }))
    ));
}

#[test]
fn cli_parse_product_create() {
    let cli = Cli::try_parse_from(["oz", "product", "create", "SKU-1", "Widget", "999"]).unwrap();
    match cli.command {
        Some(Command::Product(ProductArgs {
            action: ProductAction::Create {
                sku, name, price, ..
            },
        })) => {
            assert_eq!(sku, "SKU-1");
            assert_eq!(name, "Widget");
            assert_eq!(price, 999);
        }
        _ => panic!("expected Product::Create"),
    }
}

#[test]
fn cli_parse_product_get() {
    let cli = Cli::try_parse_from(["oz", "product", "get", "ABC"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Product(ProductArgs {
            action: ProductAction::Get { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_category_list() {
    let cli = Cli::try_parse_from(["oz", "category", "list"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Category(CategoryArgs {
            action: CategoryAction::List {
                limit: None,
                offset: None
            },
            ..
        }))
    ));
}

#[test]
fn cli_parse_inventory_get() {
    let cli = Cli::try_parse_from(["oz", "inventory", "get", "SKU-001"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Inventory(InventoryArgs {
            action: InventoryAction::Get { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_sale_list() {
    let cli = Cli::try_parse_from(["oz", "sale", "list"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Sale(SaleArgs {
            action: SaleAction::List {
                limit: None,
                offset: None
            },
            ..
        }))
    ));
    assert_eq!(cli.format, OutputFormat::Text, "text is the default");
}

/// CLI-SALE-LIST-FORMAT-01: `--format` is global now, so `sale list --format
/// json` parses (the flag may follow the subcommand) and an unknown format is
/// refused by clap before any database is opened.
#[test]
fn cli_parse_sale_list_accepts_json_and_refuses_unknown_formats() {
    let cli = Cli::try_parse_from(["oz", "sale", "list", "--format", "json"]).unwrap();
    assert_eq!(cli.format, OutputFormat::Json);
    assert!(matches!(
        cli.command,
        Some(Command::Sale(SaleArgs {
            action: SaleAction::List {
                limit: None,
                offset: None
            },
            ..
        }))
    ));

    let err = Cli::try_parse_from(["oz", "sale", "list", "--format", "yaml"])
        .expect_err("clap must refuse an unknown output format");
    assert!(
        err.to_string().contains("yaml") || err.to_string().contains("invalid value"),
        "the refusal must name the bad format: {err}"
    );
}

#[test]
fn cli_parse_customer_list() {
    let cli = Cli::try_parse_from(["oz", "customer", "list"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Customer(CustomerArgs {
            action: CustomerAction::List {
                limit: None,
                offset: None
            },
            ..
        }))
    ));
}

#[test]
fn cli_parse_user_list() {
    let cli = Cli::try_parse_from(["oz", "user", "list"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::User(UserArgs {
            action: UserAction::List {
                limit: None,
                offset: None
            },
            ..
        }))
    ));
}

#[test]
fn cli_parse_backup() {
    let cli = Cli::try_parse_from(["oz", "backup", "-o", "backup.db"]).unwrap();
    match cli.command {
        Some(Command::Backup { output, verify }) => {
            assert_eq!(output, "backup.db");
            assert!(!verify, "--verify is opt-in");
        }
        _ => panic!("expected Backup"),
    }
}

#[test]
fn cli_parse_restore() {
    let cli = Cli::try_parse_from(["oz", "restore", "-i", "backup.db"]).unwrap();
    match cli.command {
        Some(Command::Restore { input }) => assert_eq!(input, "backup.db"),
        _ => panic!("expected Restore"),
    }
}

#[test]
fn cli_parse_default_db() {
    let cli = Cli::try_parse_from(["oz", "migrate"]).unwrap();
    // Program state lives under var/ so the repo root stays clean and
    // scripts/verify/verify-root-policy.py keeps its no-patterns allowlist honest.
    assert_eq!(cli.db, "var/kasir.db");
}

#[test]
fn cli_parse_custom_db() {
    let cli = Cli::try_parse_from(["oz", "--db", "custom.db", "migrate"]).unwrap();
    assert_eq!(cli.db, "custom.db");
}

#[test]
fn cli_parse_export() {
    let cli =
        Cli::try_parse_from(["oz", "export", "-o", "data.kasirpkg", "-p", "secret123"]).unwrap();
    match cli.command {
        Some(Command::Export {
            output, password, ..
        }) => {
            assert_eq!(output, "data.kasirpkg");
            assert_eq!(password, "secret123");
        }
        _ => panic!("expected Export"),
    }
}

#[test]
fn cli_parse_import() {
    let cli = Cli::try_parse_from([
        "oz",
        "import",
        "-i",
        "data.kasirpkg",
        "-p",
        "secret123",
        "--dry-run",
    ])
    .unwrap();
    match cli.command {
        Some(Command::Import {
            input,
            password,
            dry_run,
            allow_owner_import,
        }) => {
            assert_eq!(input, "data.kasirpkg");
            assert_eq!(password, "secret123");
            assert!(dry_run);
            assert!(!allow_owner_import);
        }
        _ => panic!("expected Import"),
    }
}

#[test]
fn cli_parse_sale_get() {
    let cli = Cli::try_parse_from(["oz", "sale", "get", "some-id"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Sale(SaleArgs {
            action: SaleAction::Get { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_sale_update_status() {
    let cli = Cli::try_parse_from(["oz", "sale", "update-status", "some-id", "completed"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Sale(SaleArgs {
            action: SaleAction::UpdateStatus { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_category_create() {
    let cli = Cli::try_parse_from([
        "oz",
        "category",
        "create",
        "cat-drinks",
        "Beverages",
        "#06b6d4",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Category(CategoryArgs {
            action: CategoryAction::Create { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_user_create() {
    let cli = Cli::try_parse_from([
        "oz",
        "user",
        "create",
        "jdoe",
        "hash123",
        "John Doe",
        "role-staff",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::User(UserArgs {
            action: UserAction::Create { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_customer_create() {
    let cli = Cli::try_parse_from([
        "oz",
        "customer",
        "create",
        "Alice",
        "--email",
        "alice@test.com",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Customer(CustomerArgs {
            action: CustomerAction::Create { .. },
            ..
        }))
    ));
}

#[test]
fn cli_parse_inventory_adjust() {
    let cli = Cli::try_parse_from(["oz", "inventory", "adjust", "SKU-001", "+5"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Inventory(InventoryArgs {
            action: InventoryAction::Adjust { .. },
            ..
        }))
    ));
}

/// CLI-INVENTORY-ADJUST-NEGATIVE-FLAG-01: the documented form `inventory
/// adjust <sku> -3` was rejected by clap at exit 2 ("unexpected argument
/// '-3' found … use '--'"), although the help text says "-3 to sell". Negative
/// deltas are the primary use; both `-3` and the `-- -3` alias must parse to
/// the signed value.
#[test]
fn cli_parse_inventory_adjust_negative_delta() {
    let bare: [&str; 5] = ["oz", "inventory", "adjust", "SKU-001", "-3"];
    let separated: [&str; 6] = ["oz", "inventory", "adjust", "SKU-001", "--", "-3"];
    for argv in [&bare[..], &separated[..]] {
        let cli =
            Cli::try_parse_from(argv).expect("negative delta must parse without the -- workaround");
        match cli.command {
            Some(Command::Inventory(InventoryArgs {
                action: InventoryAction::Adjust { delta, .. },
            })) => assert_eq!(delta, -3),
            _ => panic!("expected inventory adjust"),
        }
    }
}

/// C12b: the surface an operator actually types. Defaults must be the safe
/// ones — a report that silently returns everything on a big store is not.
#[test]
fn cli_parse_stock_variance_defaults() {
    let cli = Cli::try_parse_from(["oz", "stock-variance"]).unwrap();
    match cli.command {
        Some(Command::StockVariance(args)) => {
            assert_eq!(args.min_difference, 1, "default hides consistent pairs");
            assert_eq!(args.limit, 100, "default is bounded, not unlimited");
        }
        _ => panic!("expected StockVariance"),
    }
}

/// Both knobs are reachable from the command line, and --db is the global flag.
#[test]
fn cli_parse_stock_variance_flags_and_db() {
    let cli = Cli::try_parse_from([
        "oz",
        "--db",
        "copy.db",
        "stock-variance",
        "--min-difference",
        "5",
        "--limit",
        "250",
    ])
    .unwrap();
    assert_eq!(cli.db, "copy.db");
    match cli.command {
        Some(Command::StockVariance(args)) => {
            assert_eq!(args.min_difference, 5);
            assert_eq!(args.limit, 250);
        }
        _ => panic!("expected StockVariance"),
    }
}

#[test]
fn cli_parse_export_csv() {
    let cli = Cli::try_parse_from(["oz", "export-csv", "daily-summary"]).unwrap();
    match cli.command {
        Some(Command::ExportCsv { kind, .. }) => assert_eq!(kind, "daily-summary"),
        _ => panic!("expected ExportCsv"),
    }
}

#[test]
fn cli_parse_export_with_types_and_password() {
    let cli = Cli::try_parse_from([
        "oz",
        "export",
        "-o",
        "backup.kasirpkg",
        "-p",
        "secret",
        "-t",
        "products,customers",
    ])
    .unwrap();
    match cli.command {
        Some(Command::Export {
            output,
            password,
            types,
            ..
        }) => {
            assert_eq!(output, "backup.kasirpkg");
            assert_eq!(password, "secret");
            assert_eq!(types, "products,customers");
        }
        _ => panic!("expected Export"),
    }
}

// ── CLI-PRODUCT-CREATE-CATEGORY-BARCODE-01: the README promises full product
//    CRUD "(SKU, name, price in minor units, category, barcode)" and `update`
//    accepts `--category-id` / `--barcode`, but `create` rejected both flags
//    with clap's "unexpected argument", so a new product could only be
//    categorised or barcoded by a follow-up update.
#[test]
fn cli_parse_product_create_accepts_category_and_barcode() {
    let cli = Cli::try_parse_from([
        "oz",
        "product",
        "create",
        "SKU-1",
        "Widget",
        "999",
        "--category-id",
        "cat-1",
        "--barcode",
        "BAR-1",
    ])
    .expect("product create must accept --category-id and --barcode");
    match cli.command {
        Some(Command::Product(ProductArgs {
            action:
                ProductAction::Create {
                    sku,
                    name,
                    price,
                    category_id,
                    barcode,
                    ..
                },
        })) => {
            assert_eq!(sku, "SKU-1");
            assert_eq!(name, "Widget");
            assert_eq!(price, 999);
            assert_eq!(category_id.as_deref(), Some("cat-1"));
            assert_eq!(barcode.as_deref(), Some("BAR-1"));
        }
        _ => panic!("expected Product::Create"),
    }
}

// ── CLI-EXPORT-CSV-TIME-WINDOW-CLAIM-01 (closed): the command used to
//    promise no window and take none. It now takes --from/--to/--output, so
//    the help must document them and the parser must accept them.
#[test]
fn export_csv_help_documents_the_optional_window() {
    use clap::CommandFactory;
    let help = Cli::command()
        .find_subcommand_mut("export-csv")
        .expect("export-csv subcommand exists")
        .render_long_help()
        .to_string();
    assert!(
        help.contains("--from") && help.contains("--to"),
        "the export-csv help must document the window flags: {help}"
    );

    let cli = Cli::try_parse_from([
        "kasir",
        "export-csv",
        "daily-summary",
        "--from",
        "2026-01-01",
        "--to",
        "2026-01-02",
        "--output",
        "report.csv",
    ])
    .expect("the window flags parse");
    match cli.command {
        Some(Command::ExportCsv {
            from, to, output, ..
        }) => {
            assert_eq!(from.as_deref(), Some("2026-01-01"));
            assert_eq!(to.as_deref(), Some("2026-01-02"));
            assert_eq!(output.as_deref(), Some("report.csv"));
        }
        other => panic!("expected export-csv, got {other:?}"),
    }
}

// ── CLI-PRODUCT-TYPE-01: product create/update accept --product-type.
#[test]
fn cli_parse_product_create_and_update_accept_product_type() {
    let cli = Cli::try_parse_from([
        "kasir",
        "product",
        "create",
        "RM-1",
        "Nasi Goreng",
        "25000",
        "--product-type",
        "restaurant",
    ])
    .expect("product create must accept --product-type");
    match cli.command {
        Some(Command::Product(ProductArgs {
            action: ProductAction::Create { product_type, .. },
        })) => assert_eq!(product_type.as_deref(), Some("restaurant")),
        _ => panic!("expected Product::Create"),
    }

    let cli = Cli::try_parse_from([
        "kasir",
        "product",
        "update",
        "RM-1",
        "Nasi Goreng",
        "25000",
        "--product-type",
        "service",
    ])
    .expect("product update must accept --product-type");
    match cli.command {
        Some(Command::Product(ProductArgs {
            action: ProductAction::Update { product_type, .. },
        })) => assert_eq!(product_type.as_deref(), Some("service")),
        _ => panic!("expected Product::Update"),
    }
}

/// CLI-NEGATIVE-NUMERIC-ARG-01: a negative numeric value must reach field
/// validation, not be rejected by clap as an unknown flag (exit 2). The
/// `--min-difference -1` form echoed "unexpected argument '-1' found" while
/// `--min-difference=-1` reached the field-named refusal; the two forms must
/// agree, and the same holds for `--limit` and the product `price` positionals.
#[test]
fn cli_negative_numeric_flags_parse_to_signed_values() {
    let cli = Cli::try_parse_from(["oz", "stock-variance", "--min-difference", "-1"])
        .expect("a negative --min-difference must parse, not read as an unknown flag");
    match cli.command {
        Some(Command::StockVariance(args)) => assert_eq!(args.min_difference, -1),
        _ => panic!("expected StockVariance"),
    }

    let cli = Cli::try_parse_from(["oz", "stock-variance", "--limit", "-1"])
        .expect("a negative --limit must parse, not read as an unknown flag");
    match cli.command {
        Some(Command::StockVariance(args)) => assert_eq!(args.limit, -1),
        _ => panic!("expected StockVariance"),
    }

    let cli = Cli::try_parse_from(["oz", "product", "create", "NEG-1", "Neg", "-5"])
        .expect("a negative price must parse so the field validation can refuse it");
    match cli.command {
        Some(Command::Product(ProductArgs {
            action: ProductAction::Create { price, .. },
        })) => assert_eq!(price, -5),
        _ => panic!("expected Product::Create"),
    }

    let cli = Cli::try_parse_from(["oz", "product", "update", "NEG-1", "Neg", "-5"])
        .expect("a negative update price must parse so the field validation can refuse it");
    match cli.command {
        Some(Command::Product(ProductArgs {
            action: ProductAction::Update { price, .. },
        })) => assert_eq!(price, -5),
        _ => panic!("expected Product::Update"),
    }
}

#[test]
fn cli_parse_migrate_check() {
    let cli = Cli::try_parse_from(["oz", "migrate", "--check"]).unwrap();
    match cli.command {
        Some(Command::Migrate(args)) => assert!(args.check),
        other => panic!("expected migrate --check, got {other:?}"),
    }
}

#[test]
fn cli_parse_db_check_and_backup_verify() {
    let cli = Cli::try_parse_from(["oz", "db", "check", "--quick"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::Db(DbArgs {
            action: DbAction::Check { quick: true },
        }))
    ));

    let cli = Cli::try_parse_from(["oz", "backup", "--output", "b.db", "--verify"]).unwrap();
    match cli.command {
        Some(Command::Backup { output, verify }) => {
            assert_eq!(output, "b.db");
            assert!(verify);
        }
        other => panic!("expected backup --verify, got {other:?}"),
    }
}

#[test]
fn readme_lists_every_top_level_command() {
    let readme = include_str!("../README.md");
    let documented: std::collections::BTreeSet<&str> = readme
        .lines()
        .filter_map(|line| line.strip_prefix("| `kasir "))
        .filter_map(|rest| rest.split([' ', '|']).next())
        .map(|token| token.trim_end_matches('`'))
        .filter(|token| !token.starts_with('-'))
        .collect();

    let cli = Cli::command();
    let actual: std::collections::BTreeSet<String> = cli
        .get_subcommands()
        .map(|command| command.get_name().to_string())
        .collect();

    let missing: Vec<&String> = actual
        .iter()
        .filter(|name| !documented.contains(name.as_str()))
        .collect();
    let stale: Vec<&&str> = documented
        .iter()
        .filter(|name| !actual.contains(**name))
        .collect();

    assert!(
        missing.is_empty(),
        "README's subcommand table is missing: {missing:?}"
    );
    assert!(
        stale.is_empty(),
        "README documents subcommands clap does not have: {stale:?}"
    );
}

#[test]
fn debug_output_never_carries_command_secrets() {
    // Export/Import carry an encryption password and user create/set-pin
    // carry a PIN (hash); a derived Debug would print them into any log
    // or panic that formats the parsed command. Debug must name the
    // variant only.
    let export = Command::Export {
        output: "backup.kasirpkg".to_string(),
        types: "all".to_string(),
        password: "export-secret-value".to_string(),
    };
    let shown = format!("{export:?}");
    assert_eq!(shown, "Export");
    assert!(!shown.contains("export-secret-value"));

    let set_pin = UserAction::SetPin {
        id: "user-1".to_string(),
        pin: "97531".to_string(),
    };
    let shown = format!("{set_pin:?}");
    assert_eq!(shown, "SetPin");
    assert!(!shown.contains("97531"));
}
