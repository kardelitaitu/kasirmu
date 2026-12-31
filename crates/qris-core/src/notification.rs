//! Android Bank Push Notification Parser & Matching Engine for QRIS.
//!
//! Provides zero-MDR automated verification of incoming QRIS payments by parsing
//! push notification text from Indonesian banking and e-wallet applications without
//! requiring third-party payment gateway fees or manual cashier transaction audits.
//!
//! Key types:
//! - [`BankNotification`]: Structured payment data extracted from push notification.
//! - [`parse_notification`]: Regex parser for raw notification text and app package names.
//! - [`QrisMatchEngine`]: Deduplication cache and pending invoice amount/unique-code matcher.
//! - [`MatchResult`]: Deterministic outcome of evaluating a notification against a sale.

use regex::Regex;
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Structured payment record extracted from an Android push notification.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct BankNotification {
    /// Android package name of the banking/e-wallet application (e.g. `com.bca`).
    pub package_name: String,
    /// Canonical provider name (e.g. "BCA", "Mandiri", "BRI", "Bank Jatim", "GoPay", "ShopeePay", "DANA", "OVO", "BNI", "BSI", "QRIS").
    pub provider: String,
    /// Amount extracted in minor currency units (for IDR, whole rupiah as `i64`).
    pub amount_minor: i64,
    /// Formatted display amount (e.g. "Rp 50.000").
    pub amount_formatted: String,
    /// Extracted sender / customer name or phone number, if present in the notification.
    pub sender_name: Option<String>,
    /// Raw unparsed notification text body.
    pub raw_text: String,
    /// Notification delivery timestamp in milliseconds since Unix epoch.
    pub timestamp_ms: u64,
}

/// Exact package names of Indonesian banks and e-wallets.
///
/// Matching is exact, never prefix and never case-folded: Android
/// package names are attacker-controlled and case-sensitive (anyone
/// can publish `com.bca.evil`, and `COM.BCA` is a different app from
/// `com.bca` that can co-exist with it), so a prefix or lowercased
/// match would let a spoofed app inherit a bank's trust and
/// auto-confirm a sale. New legitimate packages are added here
/// explicitly, in their exact manifest spelling.
const BCA_PACKAGES: &[&str] = &["com.bca", "id.co.bca", "id.co.bca.mybca"];
const MANDIRI_PACKAGES: &[&str] = &["id.bmri.livin", "id.co.mandiri.livin"];
const BRI_PACKAGES: &[&str] = &["id.co.bri.brimo", "id.co.bri"];
const BANK_JATIM_PACKAGES: &[&str] = &[
    "com.bankjatim.jatimmobile",
    "id.co.bankjatim",
    "id.co.bankjatim.mobile",
];
const GOPAY_PACKAGES: &[&str] = &["com.gojek.gobiz", "com.gojek.merchant", "com.gojek.app"];
const SHOPEE_PACKAGES: &[&str] = &[
    "com.shopeepay.merchant",
    "com.shopeepay.id",
    "com.shopee.id",
];
const DANA_PACKAGES: &[&str] = &["id.dana"];
const OVO_PACKAGES: &[&str] = &["ovo.id"];
const BNI_PACKAGES: &[&str] = &["id.co.bni", "com.bni"];
const BSI_PACKAGES: &[&str] = &["id.co.bankbsi", "com.bsi"];

/// Keywords indicating incoming credit or successful payment receipt.
const PAYMENT_KEYWORDS: &[&str] = &[
    "qris",
    "transfer masuk",
    "dana masuk",
    "saldo masuk",
    "pembayaran",
    "diterima",
    "berhasil",
    "payment received",
    "incoming transfer",
    "transaksi berhasil",
    "terima uang",
];

/// Keywords indicating outward debits, bill payments, or security OTPs to reject.
///
/// Twin of the Kotlin parser's list
/// (`apps/mobile-tauri/gen/android/.../QrisNotificationParser.kt`):
/// keep the two in step -- graded phrase for phrase by
/// `scripts/verify/verify-qris-parser-parity.py`. Every group below
/// carries a payment keyword
/// ("berhasil"/"qris"/"pembayaran") and an amount, so without the
/// reject phrase money paid out -- or never arrived -- reads as money
/// arriving and can auto-confirm a pending sale. Refusing is
/// fail-safe: a settled text that also mentions one of these falls
/// back to manual confirmation instead of confirming wrongly.
const REJECT_KEYWORDS: &[&str] = &[
    "transfer keluar",
    "pembelian",
    "beli pulsa",
    "pulsa",
    "tagihan",
    "anda telah membayar",
    "kamu telah bayar",
    "saldo terpotong",
    "kamu telah kirim",
    "debet",
    "debit",
    "otp",
    "kode rahasia",
    "jangan berikan",
    "pin anda",
    "kode verifikasi",
    // Outgoing phrasing, subject-anchored so a payer-subject incoming
    // text ("BUDI membayar ..., dana masuk") still parses. Includes
    // the plain subject+verb forms, where "berhasil" sits elsewhere
    // in the text ("Anda membayar Rp 50.000 ke TOKO. Transaksi
    // berhasil.").
    "kamu mengirim",
    "anda mengirim",
    "kamu telah mengirim",
    "anda telah mengirim",
    "kamu berhasil mengirim",
    "anda berhasil mengirim",
    "kamu berhasil kirim",
    "anda berhasil kirim",
    "kamu berhasil membayar",
    "anda berhasil membayar",
    "anda membayar",
    "kamu membayar",
    "anda bayar",
    "kamu bayar",
    "anda kirim",
    "kamu kirim",
    "penarikan",
    "tarik tunai",
    // Non-settled QRIS states: awaiting-payment, processing, failed,
    // cancelled, expired, rejected and refunded invoices.
    "gagal",
    "tidak berhasil",
    "belum berhasil",
    "belum diterima",
    "belum masuk",
    "belum dibayar",
    "menunggu pembayaran",
    "sedang diproses",
    "dalam proses",
    "pending",
    "tertunda",
    "dibatalkan",
    "pembatalan",
    "transaksi batal",
    "kedaluwarsa",
    "kadaluarsa",
    "expired",
    "ditolak",
    "penolakan",
    "declined",
    "refund",
    "pengembalian dana",
    "dikembalikan",
    "reversal",
    "chargeback",
    "payment failed",
    "transaction failed",
    "payment pending",
    "cancelled",
    "canceled",
    // Negated/unconfirmed settlement. Phrases stay specific (never
    // bare "tidak"/"belum") so a settled text using those words for
    // something else ("tidak ada biaya admin") still parses.
    "tidak diterima",
    "tidak masuk",
    "tidak dibayar",
    "tidak terbayar",
    "belum terbayar",
    "belum lunas",
    "tidak lunas",
    "belum sukses",
    "tidak sukses",
    "belum terkonfirmasi",
    "tidak terkonfirmasi",
    "menunggu konfirmasi",
    "belum ada pembayaran",
    // Promo/offer pushes: no money has moved. A cashback figure alone
    // does not refuse; it is set aside as a non-payment figure.
    "promo",
    "diskon",
    "voucher",
    "penawaran",
];

/// Wallet top-up phrasing ("top up"/"top-up"/"topup", "isi saldo"):
/// the owner funding their own e-wallet, notified with the same
/// "berhasil"/"diterima"/"saldo masuk" payment keywords and a round
/// Rp figure. Only the spellings where "saldo" sits in the figure's
/// own clause were set aside as a balance figure, so "Top up DANA
/// sebesar Rp 50.000 berhasil" read as money arriving and could
/// auto-confirm a pending sale against the owner's own money. A
/// pattern, not REJECT_KEYWORDS entries: that list is graded phrase
/// for phrase against the Kotlin twin
/// (`scripts/verify/verify-qris-parser-parity.py`), and this is the
/// Rust port of its TOP_UP_REGEX. Refusing is fail-safe -- a settled
/// payment mentioning a top-up falls back to manual confirmation.
/// A pattern that fails to compile refuses rather than admits.
fn is_wallet_top_up(lower_text: &str) -> bool {
    Regex::new(r"\b(?:top[\s\p{Z}-]?up|isi[\s\p{Z}]+saldo)\b")
        .map(|re| re.is_match(lower_text))
        .unwrap_or(true)
}

/// Outgoing money the reject phrases do not spell: the Rust port
/// of the Kotlin parser's OUTGOING_DIRECTION / OUTGOING_SPEND /
/// OUTGOING_SUBJECT patterns. Subject-less direction ("Transfer
/// Rp 50.000 ke BUDI berhasil", the owner paying a merchant by
/// QRIS scan), spend with no destination ("Pengeluaran QRIS
/// ...", "... saldo berkurang", "Pembayaran PLN Rp 50.000
/// berhasil", "Belanja QRIS ...", "Isi ulang ...",
/// debt repayment "Pembayaran pinjaman/kredit/utang/hutang ..."),
/// anda/kamu with an auxiliary ("Anda sudah membayar ...",
/// "Anda telah melakukan pembayaran ..."), and owner-as-payer
/// forms with no destination at all (English "You paid ...",
/// "Your QRIS payment ..."; Indonesian possessives "Pembayaran
/// QRIS Anda ...", "pembayaranmu ...", where anda/kamu follows
/// the noun instead of preceding the verb) all carry the
/// pembayaran/berhasil/qris payment keywords and match no reject
/// phrase, so without this refusal money that left reads as
/// money arriving and can auto-confirm a pending sale. The
/// destination decides direction: an outgoing verb followed
/// within its clause by ke/kepada/to a named other party
/// refuses, while destinations naming the owner's own account
/// or wallet ("ke rekening kamu", "ke OVO Anda", a bare trailing
/// "ke saldo") are settled-incoming phrasing and stay admitted;
/// "ke rekening <number>" is another party's account and
/// refuses. The regex crate has no lookahead, so the Kotlin
/// patterns' lookaheads (destination exemptions, "transfer
/// masuk", belanja's trailing letter) are checked in code.
/// Refusing is fail-safe -- a settled payment whose text also
/// carries an outgoing clause falls back to manual confirmation.
/// A pattern that fails to compile refuses rather than admits.
fn is_outgoing_payment(lower_text: &str) -> bool {
    let patterns = [
        r"\b(?:dana|uang|saldo) keluar\b|\bpayment sent\b",
        r"\b(?:berbelanja|withdraw(?:al|n)?|cash[ -]?out|isi ulang|cicilan|angsuran)\b|\bbelanja (?:qris|online|di|rp\.?)(?:[^a-z]|$)|\bpembayaran (?:pln|listrik|bpjs|pdam|telkom|indihome|internet|telepon|pascabayar|pajak|kartu kredit|pinjaman|kredit|utang|hutang)\b|\b(?:pengeluaran(?:mu|nya)?|berkurang)\b",
        // Owner-as-payer with no destination: you/your forms and
        // Indonesian possessives. You/your receiving and
        // destinations naming the owner's own account ("ke
        // rekening anda", "credited to your account") do not
        // match and still parse.
        r"\byou (?:(?:have|just|successfully) ){0,2}(?:paid|pay|sent|send|transferred|transfer)\b|\byour (?:qris )?(?:payment|transfer)\b|\b(?:pembayaran|transfer|pengiriman)(?: qris)? (?:anda|kamu)\b|\b(?:pembayaran|transfer|pengiriman)mu\b",
    ];
    if patterns
        .iter()
        .any(|pat| Regex::new(pat).map_or(true, |re| re.is_match(lower_text)))
    {
        return true;
    }

    // Subject + auxiliary chain + outgoing verb. Passive forms
    // (dibayar/dikirim) are excluded here: with no ke destination
    // they describe money arriving, and the direction check
    // below refuses them when a ke destination names another
    // party. "anda transfer masuk" is incoming, not outgoing.
    let subject_re = match Regex::new(
        r"\b(?:anda|kamu) (?:(?:telah|sudah|baru saja|berhasil) ){0,2}(melakukan (?:pembayaran|transfer|pengiriman)|membayar(?:kan)?|bayar|mengirim(?:kan)?|kirim(?:kan)?|mentransfer|transfer)\b",
    ) {
        Ok(re) => re,
        Err(_) => return true,
    };
    for caps in subject_re.captures_iter(lower_text) {
        if let (Some(whole), Some(verb)) = (caps.get(0), caps.get(1))
            && !(verb.as_str() == "transfer" && lower_text[whole.end()..].starts_with(" masuk"))
        {
            return true;
        }
    }

    // Direction: outgoing verb, then ke/kepada/to within the same
    // clause (the window may cross figure-internal dots, "50.000",
    // but not a sentence stop or ";"), naming a non-owner party.
    let verb_re = match Regex::new(
        r"\b(?:transfer|ditransfer|mentransfer|pembayaran|bayar(?:kan)?|membayar(?:kan)?|dibayar|dibayarkan|kirim(?:kan)?|mengirim(?:kan)?|dikirim(?:kan)?|terkirim|payment|paid|sent|send|pay)\b",
    ) {
        Ok(re) => re,
        Err(_) => return true,
    };
    let marker_re = match Regex::new(r"\b(?:kepada|ke|to) ") {
        Ok(re) => re,
        Err(_) => return true,
    };
    for verb in verb_re.find_iter(lower_text) {
        for marker in marker_re.find_iter(&lower_text[verb.end()..]) {
            let between = &lower_text[verb.end()..verb.end() + marker.start()];
            if between.chars().count() > 80 || !clause_window_open(between) {
                break;
            }
            let destination = &lower_text[verb.end() + marker.end()..];
            if !is_owner_destination(destination) {
                return true;
            }
        }
    }
    false
}

/// Whether a verb-to-destination window stays inside one clause:
/// no ";", and every "." is figure-internal (followed by a digit,
/// or a space and a digit).
fn clause_window_open(between: &str) -> bool {
    let mut chars = between.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ';' {
            return false;
        }
        if c == '.' {
            match chars.peek() {
                Some(d) if d.is_ascii_digit() => {}
                Some(' ') => {
                    let mut look = chars.clone();
                    look.next();
                    if !look.next().is_some_and(|d| d.is_ascii_digit()) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }
    true
}

/// Whether a ke/kepada/to destination names the owner's own
/// account or wallet ("rekening kamu", "OVO Anda", bare "saldo"
/// at a clause end) rather than another party ("TOKO MAJU",
/// "rekening 123456", "saldo BUDI").
fn is_owner_destination(destination: &str) -> bool {
    let mut words = destination
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let Some(first) = words.next() else {
        return false;
    };
    if matches!(first, "kamu" | "anda" | "you" | "your") {
        return true;
    }
    if matches!(
        first,
        "rekening"
            | "saldo"
            | "akun"
            | "dompet"
            | "toko"
            | "merchant"
            | "account"
            | "wallet"
            | "ovo"
            | "dana"
            | "gopay"
            | "shopeepay"
    ) && words
        .next()
        .is_some_and(|w| matches!(w, "kamu" | "anda" | "you" | "your"))
    {
        return true;
    }
    if matches!(first, "rekening" | "saldo" | "akun" | "dompet") {
        let rest = destination[first.len()..].trim_start();
        return rest.is_empty() || rest.starts_with(['.', ',', ';', '|']);
    }
    false
}

/// Parse raw notification text and package name into a structured [`BankNotification`].
///
/// Returns `None` if:
/// - The package name is not an exact known bank/e-wallet package. Payment
///   keywords in the text are never sufficient on their own: any app can
///   post "QRIS masuk Rp 50.000", so unknown apps are refused outright
///   (fail-safe default; widening this is an owner product decision).
/// - The text lacks incoming payment keywords (promos and balance-info
///   pushes from a real bank app are not payments).
/// - The text contains outward debit or OTP keywords.
/// - No unambiguous valid IDR monetary amount could be extracted.
///
/// # Examples
///
/// ```
/// use qris_core::notification::parse_notification;
///
/// let notif = parse_notification(
///     "com.bca",
///     Some("BCA mobile"),
///     "QRIS Masuk: Rp 150.000 dari SITI NURHALIZA 15/09 11:20:05",
///     1726400000000,
/// ).expect("should parse BCA notification");
///
/// assert_eq!(notif.provider, "BCA");
/// assert_eq!(notif.amount_minor, 150_000);
/// assert_eq!(notif.sender_name.as_deref(), Some("SITI NURHALIZA"));
/// ```
pub fn parse_notification(
    package_name: &str,
    title: Option<&str>,
    text: &str,
    timestamp_ms: u64,
) -> Option<BankNotification> {
    let combined_text = match title {
        Some(t) if !t.trim().is_empty() => format!("{t} | {text}"),
        _ => text.to_string(),
    };
    let scan_texts = keyword_scan_variants(&combined_text);
    // Refusals additionally scan the exotic-joined reading; the
    // payment keyword deliberately does not (see
    // exotic_joined_variant).
    let exotic_joined = exotic_joined_variant(&combined_text);
    let refusal_texts: Vec<&str> = scan_texts
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(exotic_joined.as_str()))
        .collect();

    // 1. The package must be an exact known payment app AND the text must
    //    carry an incoming-payment keyword. Either alone is forgeable or
    //    incidental (spoofed package, promo push). Exact match on the
    //    package as Android reports it: lowercasing first would admit
    //    case-variant spoofs (`COM.BCA` is not `com.bca`).
    if !is_known_payment_app(package_name) {
        return None;
    }
    if !scan_texts
        .iter()
        .any(|t| PAYMENT_KEYWORDS.iter().any(|k| t.contains(k)))
    {
        return None;
    }

    // 2. Reject debits, outward transfers, and OTPs
    if refusal_texts
        .iter()
        .any(|t| REJECT_KEYWORDS.iter().any(|k| t.contains(k)))
    {
        return None;
    }
    if refusal_texts.iter().any(|t| is_wallet_top_up(t)) {
        return None;
    }
    if refusal_texts.iter().any(|t| is_outgoing_payment(t)) {
        return None;
    }

    // 3. Extract amount
    let amount_minor = extract_amount(&combined_text)?;
    if amount_minor <= 0 {
        return None;
    }

    // 4. Resolve provider and sender
    let provider = resolve_provider(package_name);
    let sender_name = extract_sender_name(&combined_text);
    let amount_formatted = format_idr(amount_minor);

    Some(BankNotification {
        package_name: package_name.to_string(),
        provider,
        amount_minor,
        amount_formatted,
        sender_name,
        raw_text: combined_text,
        timestamp_ms,
    })
}

/// Lowercased copies of the notification text for keyword scanning.
///
/// Keyword phrases are spelled with ASCII spaces, but bank pushes
/// join words with NBSP and friends, and zero-width format
/// characters can hide inside a word: scanning the raw lowercased
/// text let "transfer\u{00a0}keluar" and "anda mem\u{200b}bayar"
/// evade the reject list while still carrying a plain payment
/// keyword, so money that left read as money arriving. Two
/// variants are scanned because a format character is ambiguous:
/// stripped, it rejoins a split word ("mem\u{200b}bayar" ->
/// "membayar"); spaced, it separates joined words
/// ("isi\u{200b}saldo" -> "isi saldo"). Either variant matching a
/// reject phrase refuses. Unicode whitespace collapses to one
/// ASCII space in both. Amount and sender extraction keep the
/// original text -- their guards already treat those characters
/// as separators, and raw-text identity stays byte-faithful.
fn keyword_scan_variants(text: &str) -> [String; 2] {
    let mut stripped = String::with_capacity(text.len());
    let mut spaced = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}'
        ) {
            push_scan_space(&mut spaced);
        } else if c.is_whitespace() {
            push_scan_space(&mut stripped);
            push_scan_space(&mut spaced);
        } else {
            stripped.extend(c.to_lowercase());
            spaced.extend(c.to_lowercase());
        }
    }
    [stripped, spaced]
}

/// Refusal-only third reading, twin of the Android parser's
/// `exoticJoinedVariant`: exotic whitespace (NBSP and kin) and
/// format characters removed outright instead of spaced, ASCII
/// whitespace collapsed as usual. Exotic whitespace is ambiguous
/// exactly like a format character -- between words it separates
/// ("tidak\u{00a0}diterima"), inside a word it splits
/// ("ga\u{00a0}gal", "tidak diter\u{00a0}ima",
/// "Anda memba\u{00a0}yar") -- but both readings above space it,
/// so an NBSP split inside a reject word evaded every refusal
/// while the plain payment keywords still matched, and money
/// that never settled (or already left) read as money arriving.
/// Scanning this reading for refusals only closes that without
/// widening acceptance: a payment keyword split by NBSP stays
/// unrecognised and falls back to manual confirmation, never
/// the reverse. ASCII space/tab/newline are not removed -- they
/// are ordinary word separators, and joining across them would
/// invent reject substrings across legitimate word boundaries;
/// exotic whitespace between words can still join two words
/// into a refusal here, which is fail-safe (manual
/// confirmation). The removed set is every Unicode space except
/// the ASCII space itself, plus U+0085 and the format
/// characters: NBSP, ogham, en/em and thin spaces,
/// line/paragraph separators, narrow NBSP, medium mathematical
/// space, ideographic space.
fn exotic_joined_variant(text: &str) -> String {
    let mut joined = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\u{0085}'
                | '\u{00a0}'
                | '\u{1680}'
                | '\u{2000}'..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{00ad}'
                | '\u{200b}'..='\u{200d}'
                | '\u{2060}'
                | '\u{feff}'
        ) {
            // Removed outright: a split word rejoins.
        } else if c.is_whitespace() {
            push_scan_space(&mut joined);
        } else {
            joined.extend(c.to_lowercase());
        }
    }
    joined
}

fn push_scan_space(out: &mut String) {
    if !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}

fn package_in(pkg: &str, packages: &[&str]) -> bool {
    packages.contains(&pkg)
}

fn is_known_payment_app(pkg: &str) -> bool {
    package_in(pkg, BCA_PACKAGES)
        || package_in(pkg, MANDIRI_PACKAGES)
        || package_in(pkg, BRI_PACKAGES)
        || package_in(pkg, BANK_JATIM_PACKAGES)
        || package_in(pkg, GOPAY_PACKAGES)
        || package_in(pkg, SHOPEE_PACKAGES)
        || package_in(pkg, DANA_PACKAGES)
        || package_in(pkg, OVO_PACKAGES)
        || package_in(pkg, BNI_PACKAGES)
        || package_in(pkg, BSI_PACKAGES)
}

/// Provider identity comes from the package alone. Notification text is
/// untrusted: it can mention another bank, and substring checks misfire
/// (e.g. "pribadi" contains "bri").
fn resolve_provider(pkg: &str) -> String {
    if package_in(pkg, BCA_PACKAGES) {
        "BCA".to_string()
    } else if package_in(pkg, MANDIRI_PACKAGES) {
        "Mandiri".to_string()
    } else if package_in(pkg, BRI_PACKAGES) {
        "BRI".to_string()
    } else if package_in(pkg, BANK_JATIM_PACKAGES) {
        "Bank Jatim".to_string()
    } else if package_in(pkg, GOPAY_PACKAGES) {
        "GoPay".to_string()
    } else if package_in(pkg, SHOPEE_PACKAGES) {
        "ShopeePay".to_string()
    } else if package_in(pkg, BNI_PACKAGES) {
        "BNI".to_string()
    } else if package_in(pkg, BSI_PACKAGES) {
        "BSI".to_string()
    } else if package_in(pkg, OVO_PACKAGES) {
        "OVO".to_string()
    } else if package_in(pkg, DANA_PACKAGES) {
        "DANA".to_string()
    } else {
        // Unreachable through parse_notification (unknown packages are
        // refused first); kept total for safety.
        "QRIS".to_string()
    }
}

/// Labels marking an Rp figure as something other than the paid amount:
/// account balance, fees, deductions, cashback. Such figures are ignored
/// when identifying the payment amount; they never become it.
const NON_PAYMENT_LABELS: &[&str] = &[
    "saldo", "balance", "sisa", "biaya", "fee", "admin", "potongan", "cashback",
];

/// Extract the paid Rupiah amount as integer minor units (`i64`, whole
/// rupiah).
///
/// Every Rp/IDR figure in the text is considered, not just the first:
/// balance/fee figures (labelled `saldo`, `biaya`, ...) are set aside, and
/// the remaining figures must agree on exactly one value. Distinct
/// unlabelled figures are ambiguous — guessing either could confirm the
/// wrong sale — so the result is `None`. An abbreviated (`Rp50rb`),
/// space-grouped (`Rp 50 000`), separator-grouped (`Rp 50-000`) or
/// exponent (`Rp 5e4`) figure likewise refuses: the captured digits
/// alone are not the amount, and returning them (`50` for `Rp50rb`)
/// could confirm a pending sale of that smaller amount. A malformed or
/// fractional (non-zero sen) payment figure also refuses: whole-rupiah
/// minor units cannot represent it, and silently rescaling it (the old
/// `Rp 50,50` -> 5050) inflates the amount a hundredfold.
pub fn extract_amount(text: &str) -> Option<i64> {
    // Candidate number tokens labelled Rp/IDR, prefix or suffix form.
    // A sign attached to the figure (`-Rp 50.000`, `Rp -50.000`,
    // `-50.000 Rp`, unicode minus included) marks money leaving, not
    // arriving: such a candidate is flagged signed and poisons the
    // extraction below unless it is a labelled balance/fee figure.
    // A spaced dash (`- Rp 50.000`) is punctuation, not a sign.
    let prefix_re = Regex::new(r"(?i)\b(?:rp\.?|idr)\s*([0-9](?:[0-9.,]*[0-9])?)").ok()?;
    let signed_prefix_re =
        Regex::new(r"(?i)\b(?:rp\.?|idr)\s*[-\u{2212}]\s*([0-9](?:[0-9.,]*[0-9])?)").ok()?;
    let suffix_re = Regex::new(r"(?i)([0-9](?:[0-9.,]*[0-9])?)\s*(?:rp|idr)\b").ok()?;

    // (digit span start, digit span end, signed)
    let mut candidates: Vec<(usize, usize, bool)> = Vec::new();
    for (caps, force_signed) in prefix_re
        .captures_iter(text)
        .map(|c| (c, false))
        .chain(signed_prefix_re.captures_iter(text).map(|c| (c, true)))
        .chain(suffix_re.captures_iter(text).map(|c| (c, false)))
    {
        if let (Some(whole), Some(m)) = (caps.get(0), caps.get(1)) {
            let attached_sign = text[..whole.start()]
                .chars()
                .next_back()
                .is_some_and(|c| c == '-' || c == '\u{2212}');
            let span = (m.start(), m.end(), force_signed || attached_sign);
            if !candidates.iter().any(|c| (c.0, c.1) == (span.0, span.1)) {
                candidates.push(span);
            }
        }
    }
    candidates.sort_unstable();
    if candidates.is_empty() {
        return None;
    }

    let lower = text.to_lowercase();
    let mut amount: Option<i64> = None;
    for (i, &(start, end, signed)) in candidates.iter().enumerate() {
        if is_non_payment_figure(&lower, &candidates, i) {
            continue;
        }
        if signed {
            // Money leaving must never read as a payment received.
            return None;
        }
        if is_truncated_figure(text, start, end) {
            // Abbreviated/grouped figure: digits alone are not the
            // amount, and guessing the scale could confirm the wrong
            // sale.
            return None;
        }
        // A malformed/fractional payment figure poisons the extraction:
        // falling back to another figure would be guessing.
        let value = parse_idr_amount_str(&text[start..end])?;
        match amount {
            None => amount = Some(value),
            Some(prev) if prev == value => {}
            Some(_) => return None,
        }
    }
    amount
}

/// Whether the candidate figure at `start..end` is only part of the
/// amount its text states: a multiplier abbreviation directly after it
/// (`Rp50rb`, `Rp 50 ribu`, `Rp 1jt`, `Rp50k`, `Rp2M` for miliar, and
/// the colloquial `-an` forms `Rp50ribuan`/`Rp1jtan`), space-grouped
/// thousands after it (`Rp 50 000`), separator-grouped thousands or an
/// exponent after it (`Rp 50-000`, `Rp 50/000`, `Rp 50_000`, `Rp 5e4`),
/// an invisible format character mid-figure (`Rp 5\u{200b}0.000`), or
/// the trailing group of a grouped suffix-form amount (`50 500 Rp`
/// captured as `500`). Twin of the Kotlin parser's
/// `MULTIPLIER_SUFFIX_REGEX` / `SPACE_GROUPED_SUFFIX_REGEX` /
/// `SEPARATOR_GROUPED_SUFFIX_REGEX` / `hasSpaceGroupedPrefix`: keep
/// the two in step. Exactly three digits not followed by another
/// digit, so a date (`Rp 50.000 15/09`), the exact-amount notation
/// (`Rp 50.000,-`), or a phone number after a plain figure is not
/// grouping. A pattern that fails to compile refuses rather than
/// admits.
fn is_truncated_figure(text: &str, start: usize, end: usize) -> bool {
    let rest = &text[end..];
    // The regex crate has no lookahead, so "three digits not followed
    // by another digit" is spelled `(?:[^0-9]|$)`.
    let patterns = [
        r"(?i)^[\s\p{Z}\u{00ad}\u{200b}-\u{200d}\u{2060}\u{feff}]*(?:rb|rbu|ribu|jt|juta|miliar|k|m)(?:-?an)?\b",
        r"^(?:[\s\p{Z}][0-9]{3}(?:[^0-9]|$)|[\s\p{Z}]*[\u{00ad}\u{200b}-\u{200d}\u{2060}\u{feff}][\s\p{Z}\u{00ad}\u{200b}-\u{200d}\u{2060}\u{feff}]*(?:[0-9]|[.,][0-9]))",
        r"^(?:[-/_'][0-9]{3}(?:[^0-9]|$)|[eE][+-]?[0-9])",
    ];
    if patterns
        .iter()
        .any(|pat| Regex::new(pat).map_or(true, |re| re.is_match(rest)))
    {
        return true;
    }
    has_grouped_prefix(text, start, end)
}

/// Whether the figure at `start..end` is the trailing group of a
/// grouped amount in suffix form: a grouping separator, exponent
/// marker or invisible format character immediately before it, itself
/// preceded by a digit (`50/500 Rp`, `5e4 Rp`, `50\u{200b}500 Rp`), or
/// a plain three-digit figure immediately preceded by a
/// one-to-three-digit group and a grouping space (`50 500 Rp`). A
/// prefix-form figure is preceded by the currency token or
/// whitespace, never by this shape.
fn has_grouped_prefix(text: &str, start: usize, end: usize) -> bool {
    let mut before = text[..start].chars().rev();
    let Some(sep) = before.next() else {
        return false;
    };
    let is_format = matches!(
        sep,
        '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}'
    );
    if matches!(sep, '/' | '_' | '\'' | 'e' | 'E') || is_format {
        return before.next().is_some_and(|c| c.is_ascii_digit());
    }
    let figure = &text[start..end];
    if figure.len() != 3 || !figure.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if !sep.is_whitespace() {
        return false;
    }
    let group_len = before.take_while(|c| c.is_ascii_digit()).count();
    (1..=3).contains(&group_len)
}

/// Whether the candidate at `index` is labelled as balance/fee/etc.
///
/// A label before the figure counts only within its own clause (after the
/// last `,`, `.`, `;`, `|` or newline since the previous figure), so
/// `saldo Rp 1.000.000. QRIS masuk Rp 50.000` taints only the first figure.
/// Punctuation between a label and its figure does not sever them: the
/// dot in `Saldo Rp. 50.000` belongs to the currency spelling, and
/// `Saldo akhir, Rp 50.000` is apposition, not a new clause -- splitting
/// on that dot or comma lost the label and read a balance figure as
/// money arriving (the Kotlin twin's `isNonPaymentFigure` strips the
/// trailing currency token before the clause split for exactly this).
/// Only a full stop with clause text after it -- a label in its own
/// earlier sentence -- still bounds the clause. A label after the
/// figure counts only when it immediately follows (a comma or other
/// separator before it does not sever it either) and is not merely
/// introducing the next figure (`Rp 50.000, biaya admin Rp 1.000`
/// labels the fee, not the payment; `Rp 1.000.000 saldo akhir. QRIS
/// masuk Rp 50.000` labels the balance). The payment phrase
/// `saldo masuk` is not a balance label.
fn is_non_payment_figure(lower: &str, candidates: &[(usize, usize, bool)], index: usize) -> bool {
    let (start, end, _) = candidates[index];
    let seg_start = if index == 0 {
        0
    } else {
        candidates[index - 1].1
    };
    let seg_end = candidates.get(index + 1).map_or(lower.len(), |c| c.0);
    // Byte offsets come from the original text; lowercasing can change
    // byte lengths for exotic characters, so slice defensively.
    let before = lower.get(seg_start..start).unwrap_or("");
    let after = lower.get(end..seg_end).unwrap_or("");

    // Strip the currency token immediately before the figure first:
    // its dot ("Rp.") is spelling, not a clause boundary, and a label
    // set off by a comma directly before it ("Saldo akhir, Rp ...")
    // is apposition. A pattern that fails to compile sets the figure
    // aside rather than admitting it as the payment.
    let Ok(trailing_currency_re) = Regex::new(r"\b(?:rp\.?|idr)\s*$") else {
        return true;
    };
    let clause_source = trailing_currency_re.replace(before, "");
    let clause_source =
        clause_source.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '|'));
    let clause = clause_source
        .rsplit(['.', ',', ';', '|', '\n'])
        .next()
        .unwrap_or("")
        .replace("saldo masuk", " ");
    if NON_PAYMENT_LABELS.iter().any(|l| clause.contains(l)) {
        return true;
    }

    let after = after.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, ':' | ',' | '-' | ';' | '|')
    });
    if after.starts_with("saldo masuk") {
        return false;
    }
    for label in NON_PAYMENT_LABELS {
        if let Some(rest) = after.strip_prefix(label) {
            let has_next = index + 1 < candidates.len();
            // No next figure: trailing label describes this one. With a
            // next figure, the label describes this one only if a clause
            // boundary separates it from that figure.
            if !has_next || rest.contains(['.', ';', '|', '\n']) {
                return true;
            }
        }
    }
    false
}

/// Parse a numeric IDR token into whole Rupiah minor units (`i64`).
///
/// Accepts plain digits, thousands grouping with a consistent `.` or `,`
/// separator (`50.000`, `1,500,000`), and an optional two-digit fraction
/// (`50.000,00`) only when the fraction is zero. A non-zero fraction
/// (`50,50`), malformed grouping (`50.00.000`, `5.0000`), or overflow
/// returns `None` rather than a rescaled or truncated value.
fn parse_idr_amount_str(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return None;
    }

    // Split off a two-digit fraction, if present. A three-digit final
    // group is thousands grouping, handled below.
    let (int_part, fraction) = match raw.rfind(['.', ',']) {
        Some(pos) if raw.len() - pos - 1 == 2 => (&raw[..pos], Some(&raw[pos + 1..])),
        _ => (raw, None),
    };
    if let Some(frac) = fraction
        && frac != "00"
    {
        return None;
    }

    let digits: String = if int_part.contains('.') || int_part.contains(',') {
        let sep = if int_part.contains('.') { '.' } else { ',' };
        if int_part.contains(if sep == '.' { ',' } else { '.' }) {
            return None; // mixed grouping separators
        }
        let mut groups = int_part.split(sep);
        let first = groups.next()?;
        if first.is_empty() || first.len() > 3 {
            return None;
        }
        let mut digits = first.to_string();
        for group in groups {
            if group.len() != 3 {
                return None;
            }
            digits.push_str(group);
        }
        digits
    } else {
        int_part.to_string()
    };

    digits.parse::<i64>().ok()
}

/// Extract sender / payer name from notification body if present.
pub fn extract_sender_name(text: &str) -> Option<String> {
    let re = Regex::new(r"(?i)\bdari\s+([A-Za-z0-9\s\.\-_]+?)(?:\s+(?:telah|berhasil|pada|sebesar|\d{2}/\d{2})|[\.,;\|]|\s*$)").ok()?;
    if let Some(caps) = re.captures(text)
        && let Some(m) = caps.get(1)
    {
        let candidate = m.as_str().trim();
        // "dari" is often followed by an amount or payment phrasing,
        // not a person ("dari Rp 50.000", "dari pembayaran QRIS"):
        // recording that as the payer pollutes receipts and dedupe.
        let first_token = candidate
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_lowercase();
        let not_a_name = matches!(
            first_token.as_str(),
            "rp" | "idr"
                | "qris"
                | "pembayaran"
                | "transfer"
                | "saldo"
                | "dana"
                | "uang"
                | "pelanggan"
        ) || candidate
            .split_whitespace()
            .any(|t| t.eq_ignore_ascii_case("rp") || t.eq_ignore_ascii_case("idr"));
        if !candidate.is_empty() && candidate.len() <= 60 && !not_a_name {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Format `i64` minor units into human-readable Indonesian Rupiah string.
pub fn format_idr(amount: i64) -> String {
    let s = amount.to_string();
    let is_neg = s.starts_with('-');
    let digits = if is_neg { &s[1..] } else { &s[..] };

    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3 + 4);
    let len = digits.len();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            formatted.push('.');
        }
        formatted.push(c);
    }

    if is_neg {
        format!("-Rp {formatted}")
    } else {
        format!("Rp {formatted}")
    }
}

/// Result of evaluating an incoming bank notification against an open checkout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchResult {
    /// Exact match with the requested checkout amount.
    Exact,
    /// Match with a unique code (*kode unik*) offset (e.g. Total 50.000 + 12 = 50.012).
    UniqueCode {
        /// Offset amount in rupiah added to the base sale.
        offset: i64,
    },
    /// Notification amount did not match the checkout total.
    Mismatch,
    /// Notification was already processed (duplicate push from OS or unlock).
    Duplicate,
    /// Notification timestamp is older than the permissible checkout TTL.
    Expired,
    /// Notification timestamp is in the future beyond tolerated clock
    /// skew; it must not confirm a sale yet and is not recorded, so it
    /// can still match once its time arrives.
    NotYetValid,
}

/// How far a notification timestamp may lie ahead of the POS clock before
/// it is treated as not yet valid. Android `postTime` and the POS clock
/// are the same device in the real listener path, so this only absorbs
/// small clock adjustments.
const MAX_FUTURE_SKEW_MS: u64 = 120_000;

/// In-memory LRU deduplication cache and payment matcher.
#[derive(Debug, Clone)]
pub struct QrisMatchEngine {
    recent_hashes: VecDeque<u64>,
    max_history: usize,
    unique_code_max: Option<i64>,
}

impl Default for QrisMatchEngine {
    fn default() -> Self {
        Self::new(100, Some(99))
    }
}

impl QrisMatchEngine {
    /// Create a new match engine with specified history size and maximum unique code offset.
    pub fn new(max_history: usize, unique_code_max: Option<i64>) -> Self {
        Self {
            recent_hashes: VecDeque::with_capacity(max_history),
            max_history,
            unique_code_max,
        }
    }

    /// Compute fingerprint for a notification.
    ///
    /// Includes sender and normalized raw text, not just package, amount
    /// and timestamp: two distinct payments of the same amount in the
    /// same millisecond (different sender) must not dedupe into one,
    /// while the identical notification re-delivered by the OS must.
    /// The sender is normalized the same way as the raw text (case
    /// and Unicode whitespace, twin of the Android bus): extraction
    /// preserves the spelling it found, so hashing it verbatim let a
    /// re-delivery respaced with NBSP/NEL -- or merely recased --
    /// carry a different sender identity and confirm twice even
    /// though its normalized raw text was identical.
    pub fn compute_hash(notif: &BankNotification) -> u64 {
        let mut hasher = DefaultHasher::new();
        notif.package_name.hash(&mut hasher);
        notif.amount_minor.hash(&mut hasher);
        notif.timestamp_ms.hash(&mut hasher);
        let normalized_sender: Option<String> = notif.sender_name.as_ref().map(|sender| {
            sender
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        });
        normalized_sender.hash(&mut hasher);
        let normalized: String = notif
            .raw_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        normalized.hash(&mut hasher);
        hasher.finish()
    }

    /// Check if a notification hash has already been recorded.
    pub fn is_duplicate(&self, notif: &BankNotification) -> bool {
        let h = Self::compute_hash(notif);
        self.recent_hashes.contains(&h)
    }

    /// Record a processed notification in the deduplication cache.
    pub fn record(&mut self, notif: &BankNotification) {
        if self.max_history == 0 {
            return;
        }
        let h = Self::compute_hash(notif);
        if self.recent_hashes.contains(&h) {
            return;
        }
        if self.recent_hashes.len() >= self.max_history {
            self.recent_hashes.pop_back();
        }
        self.recent_hashes.push_front(h);
    }

    /// Evaluate an incoming notification against an open checkout.
    ///
    /// Parameters:
    /// - `target_amount_minor`: The open sale invoice amount (minor units, whole rupiah).
    /// - `notif`: The parsed notification.
    /// - `max_age_ms`: Maximum permissible age in milliseconds (e.g. 600,000 for 10 minutes).
    /// - `current_time_ms`: Current wall-clock time in milliseconds.
    pub fn matches(
        &mut self,
        target_amount_minor: i64,
        notif: &BankNotification,
        max_age_ms: u64,
        current_time_ms: u64,
    ) -> MatchResult {
        // 1. Deduplication check
        if self.is_duplicate(notif) {
            return MatchResult::Duplicate;
        }

        // 2. Future timestamps beyond clock skew never confirm a sale
        //    and are not recorded, so they can match when due.
        if notif.timestamp_ms > current_time_ms.saturating_add(MAX_FUTURE_SKEW_MS) {
            return MatchResult::NotYetValid;
        }

        // 3. TTL expiration check
        if current_time_ms > notif.timestamp_ms && current_time_ms - notif.timestamp_ms > max_age_ms
        {
            return MatchResult::Expired;
        }

        // A zero/negative sale total is not a payable amount.
        if target_amount_minor <= 0 {
            return MatchResult::Mismatch;
        }

        // 4. Exact match
        if notif.amount_minor == target_amount_minor {
            self.record(notif);
            return MatchResult::Exact;
        }

        // 5. Unique code (*kode unik*) match
        if let Some(max_offset) = self.unique_code_max
            && notif.amount_minor > target_amount_minor
        {
            let offset = notif.amount_minor - target_amount_minor;
            if offset > 0 && offset <= max_offset {
                self.record(notif);
                return MatchResult::UniqueCode { offset };
            }
        }

        MatchResult::Mismatch
    }
}

#[cfg(test)]
#[path = "notification_tests.rs"]
mod tests;
