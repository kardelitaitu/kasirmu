//! The [`QrisPayload`] type and its parsing / serialisation logic.

use crate::{
    builder::QrisBuilder,
    crc,
    error::QrisError,
    merchant::{AdditionalData, MerchantAccountInfo},
    tag::*,
    tlv,
};

/// Largest QRIS payload, in bytes, that [`QrisPayload::parse`] will
/// look at — and that any construction door (serializer, builder,
/// [`QrisPayload::validate`], [`QrisPayload::into_dynamic`]) will
/// emit or bless.
///
/// A real QRIS string is a few hundred bytes, and even the densest QR
/// symbol (version 40, lowest error correction) holds under 3,000
/// bytes — so nothing scannable is refused. The cap exists so an
/// untrusted multi-megabyte string is refused by length alone, before
/// CRC verification or TLV parsing spend work proportional to it;
/// the construction doors refuse the same total so this crate never
/// mints a CRC-valid payload it would itself refuse to parse back.
pub const MAX_QRIS_PAYLOAD_BYTES: usize = 4096;

/// A convenience-fee block embedded in tags 55–57.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Tip {
    /// Tag 55 = `"01"`. The consumer is prompted to enter a tip amount in
    /// their payment app; no tag 56/57 detail is carried.
    Prompted,
    /// Tag 55 = `"02"`. Tag 56 carries the fixed-fee amount string (e.g. `"1000"`).
    Fixed {
        /// Fixed convenience fee amount as string.
        amount: String,
    },
    /// Tag 55 = `"03"`. Tag 57 carries the percentage string (e.g. `"2.5"`).
    ///
    /// Stored as a `String` so callers can parse to their preferred decimal type.
    Percentage {
        /// Percentage fee as string (e.g. `"2.5"`).
        percent: String,
    },
}

/// A fully parsed and CRC-verified QRIS payload.
///
/// ## Parsing
///
/// ```rust,no_run
/// use qris_core::QrisPayload;
///
/// let raw = "000201010211...6304XXXX";
/// let payload = QrisPayload::parse(raw).unwrap();
/// println!("NMID: {}", payload.nmid());
/// ```
///
/// ## Reading from a QR image (`decode` feature)
///
/// ```rust,no_run
/// # #[cfg(feature = "decode")] {
/// use qris_core::QrisPayload;
/// let payload = QrisPayload::from_image("sticker.png").unwrap();
/// # }
/// ```
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct QrisPayload {
    // ── Tags 00–01 ────────────────────────────────────────────────────────
    /// Point-of-initiation method (static or dynamic).
    pub initiation: InitiationMethod,

    // ── Tags 26–51 ────────────────────────────────────────────────────────
    /// Merchant Account Information slots. At least one is always present.
    /// The primary NMID is in `merchant_accounts[0].nmid`.
    pub merchant_accounts: Vec<MerchantAccountInfo>,

    // ── Tags 52–57 ────────────────────────────────────────────────────────
    /// Merchant Category Code (ISO 18245), e.g. `"5812"`.
    pub merchant_category_code: String,
    /// Transaction Currency (ISO 4217 numeric), e.g. `"360"` for IDR.
    pub currency: String,
    /// Transaction Amount — `None` in a static QR.
    pub amount: Option<String>,
    /// Convenience fee block (tags 55–57), if present.
    pub tip: Option<Tip>,

    // ── Tags 58–61 ────────────────────────────────────────────────────────
    /// Country Code (ISO 3166-1 alpha-2), typically `"ID"`.
    pub country_code: String,
    /// Merchant Name — up to 25 characters.
    pub merchant_name: String,
    /// Merchant City — up to 15 characters.
    pub merchant_city: String,
    /// Postal Code — optional.
    pub postal_code: Option<String>,

    // ── Tag 62 ────────────────────────────────────────────────────────────
    /// Additional Data Field Template (bill number, terminal label, etc.).
    pub additional_data: Option<AdditionalData>,

    // ── Unknown tags ──────────────────────────────────────────────────────
    /// Unrecognised tags preserved for round-trip fidelity.
    pub extra: Vec<(u8, String)>,
}

impl QrisPayload {
    // ── Construction ──────────────────────────────────────────────────────

    /// Parse a raw QRIS string and verify its CRC.
    ///
    /// Parsing is strict: structural and mandatory-tag violations refuse
    /// here rather than defaulting (missing currency is not assumed IDR,
    /// unknown initiation is not assumed static, duplicated tags are not
    /// last-wins). A payload this accepts is one a payer app reads the
    /// same way. [`QrisPayload::validate`] applies the same consistency
    /// rules to payloads constructed in code instead of parsed.
    ///
    /// # Errors
    /// - [`QrisError::TooShort`] — fewer than 8 characters
    /// - [`QrisError::TooLong`] — more than [`MAX_QRIS_PAYLOAD_BYTES`] bytes
    /// - [`QrisError::CrcMismatch`] — CRC does not match
    /// - [`QrisError::MissingTag`] — a mandatory tag (00, 01, 52, 53, 58,
    ///   59, 60, 63, or 54 on a dynamic payload) is absent
    /// - [`QrisError::InvalidTagValue`] — a tag value the spec does not allow
    /// - [`QrisError::DuplicateTag`] — a tag appears more than once
    /// - [`QrisError::NoMerchantAccount`] — no tags 26–51 found
    /// - [`QrisError::MissingNmid`] — sub-tag 02 absent in slot 0
    pub fn parse(input: &str) -> Result<Self, QrisError> {
        if input.len() > MAX_QRIS_PAYLOAD_BYTES {
            return Err(QrisError::TooLong {
                max: MAX_QRIS_PAYLOAD_BYTES,
                got: input.len(),
            });
        }
        crc::verify(input)?;
        let tlvs = tlv::parse_tlvs(input)?;
        Self::from_tlvs(tlvs)
    }

    /// Decode a QR code image file and parse the embedded QRIS string.
    ///
    /// Requires the `decode` feature.
    #[cfg(feature = "decode")]
    pub fn from_image(path: impl AsRef<std::path::Path>) -> Result<Self, QrisError> {
        let raw = crate::decode::decode_image_file(path)?;
        Self::parse(&raw)
    }

    /// Decode a QR code from raw image bytes and parse the embedded QRIS string.
    ///
    /// Requires the `decode` feature.
    #[cfg(feature = "decode")]
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, QrisError> {
        let raw = crate::decode::decode_image_bytes(bytes)?;
        Self::parse(&raw)
    }

    // ── Accessors ─────────────────────────────────────────────────────────

    /// Return the NMID from the first Merchant Account Information slot.
    ///
    /// This is the primary merchant identifier for QRIS.
    pub fn nmid(&self) -> &str {
        self.merchant_accounts
            .first()
            .map(|m| m.nmid.as_str())
            .unwrap_or("")
    }

    /// Return the provider GUID from the first Merchant Account Information slot (e.g. `"ID.CO.BANKJATIM.WWW"`).
    pub fn provider_guid(&self) -> &str {
        self.merchant_accounts
            .first()
            .map(|m| m.guid.as_str())
            .unwrap_or("")
    }

    /// Return the Merchant PAN / Account Number from the first slot, if present.
    pub fn merchant_pan(&self) -> Option<&str> {
        self.merchant_accounts
            .first()
            .and_then(|m| m.merchant_pan.as_deref())
    }

    /// Return the Merchant Criteria from the first slot, if present (e.g. `"UKE"`, `"UME"`).
    pub fn criteria(&self) -> Option<&str> {
        self.merchant_accounts
            .first()
            .and_then(|m| m.criteria.as_deref())
    }

    /// Return the friendly name of the primary acquirer/issuer (e.g. `"Bank Jatim"`).
    pub fn issuer(&self) -> String {
        self.merchant_accounts
            .first()
            .map(|m| m.provider_name())
            .unwrap_or_else(|| "Unknown".to_string())
    }

    /// Return all merchant account slots (acquirers & national aggregator).
    pub fn merchant_accounts(&self) -> &[MerchantAccountInfo] {
        &self.merchant_accounts
    }

    /// Return `true` if this is a static QR (no amount embedded).
    pub fn is_static(&self) -> bool {
        self.initiation == InitiationMethod::Static
    }

    /// Return `true` if this is a dynamic QR (amount embedded).
    pub fn is_dynamic(&self) -> bool {
        self.initiation == InitiationMethod::Dynamic
    }

    /// Return `true` if a transaction amount is present.
    pub fn has_amount(&self) -> bool {
        self.amount.is_some()
    }

    /// Return `true` if a convenience fee block is present.
    pub fn has_tip(&self) -> bool {
        self.tip.is_some()
    }

    /// Parse the amount string to whole rupiah, or `None` if absent.
    ///
    /// # Errors
    /// [`QrisError::InvalidAmount`] if the amount string is malformed.
    pub fn amount_rupiah(&self) -> Result<Option<u64>, QrisError> {
        match &self.amount {
            None => Ok(None),
            Some(s) => crate::amount::parse_amount(s).map(Some),
        }
    }

    // ── Conversion helpers ────────────────────────────────────────────────

    /// Stamp a transaction amount onto a static payload, returning a new dynamic payload.
    ///
    /// This is the most common POS pattern: scan a merchant's static sticker once,
    /// then for each transaction call `into_dynamic(amount)` to get a fresh dynamic QR.
    ///
    /// # Errors
    /// [`QrisError::InvalidAmount`] if `amount` is not a valid decimal string.
    /// [`QrisError::TooLong`] if stamping the amount pushes the wire
    /// form past [`MAX_QRIS_PAYLOAD_BYTES`].
    pub fn into_dynamic(mut self, amount: impl Into<String>) -> Result<Self, QrisError> {
        let a = amount.into();
        // Same wire rule as the parser, so the stamped payload re-parses.
        if !crate::amount::is_valid_wire_amount(&a) || crate::amount::parse_amount(&a)? == 0 {
            return Err(QrisError::InvalidAmount(a));
        }
        self.amount = Some(a);
        self.initiation = InitiationMethod::Dynamic;
        // Same total-size rule as the parser: stamping an amount
        // onto a near-cap static payload must not mint a dynamic
        // payload that no longer re-parses.
        if let Some(e) = crate::validate::total_size_error(&self) {
            return Err(e);
        }
        Ok(self)
    }

    /// Strip the amount from a dynamic payload, returning a static one.
    pub fn into_static(mut self) -> Self {
        self.amount = None;
        self.tip = None;
        self.initiation = InitiationMethod::Static;
        self
    }

    /// Convert to a [`QrisBuilder`] pre-filled with all fields for further mutation.
    pub fn into_builder(self) -> QrisBuilder {
        QrisBuilder::from_payload(self)
    }

    // ── Serialisation ─────────────────────────────────────────────────────

    /// Serialise to a valid QRIS string (CRC recalculated automatically).
    ///
    /// # Errors
    ///
    /// [`QrisError::FieldTooLong`] when a field's value exceeds the TLV's
    /// 99-byte length limit. This used to be an `assert!` inside
    /// `encode_field` (QRIS-B), so an over-long merchant name panicked here
    /// even though neither this signature nor `QrisBuilder::build` warned the
    /// caller. [`QrisError::TooLong`] when the whole wire form would
    /// exceed [`MAX_QRIS_PAYLOAD_BYTES`], the total the parser refuses.
    pub fn to_qris_string(&self) -> Result<String, QrisError> {
        // Money-field twin of the parser rule, like the display-
        // control and unemittable-tag twins in encode_field: fields
        // are public (and serde-constructible), so a payload can
        // arrive here without passing parse, the builder or
        // validate(). Emitting an amount/tip those doors refuse --
        // zero, signed, fractional, past u64::MAX, a percentage
        // past 100, or an amount on a static payload / none on a
        // dynamic one -- would mint a CRC-valid QR charging a
        // figure this crate itself will not parse back.
        match (&self.initiation, &self.amount) {
            (InitiationMethod::Static, Some(a)) => {
                return Err(QrisError::InvalidTagValue {
                    tag: TAG_AMOUNT,
                    value: a.clone(),
                    reason: "static payload must not carry a transaction amount",
                });
            }
            (InitiationMethod::Dynamic, None) => {
                return Err(QrisError::MissingTag(TAG_AMOUNT));
            }
            (_, Some(a))
                if !crate::amount::is_valid_wire_amount(a)
                    || crate::amount::parse_amount(a).map_or(true, |v| v == 0) =>
            {
                return Err(QrisError::InvalidAmount(a.clone()));
            }
            _ => {}
        }
        match &self.tip {
            Some(Tip::Fixed { amount })
                if !crate::amount::is_valid_wire_amount(amount)
                    || crate::amount::parse_amount(amount).is_err() =>
            {
                return Err(QrisError::InvalidAmount(amount.clone()));
            }
            Some(Tip::Percentage { percent }) if !crate::amount::is_valid_wire_percent(percent) => {
                return Err(QrisError::InvalidAmount(percent.clone()));
            }
            _ => {}
        }
        // Tag-identity twin of the same rule: a known tag smuggled
        // through an `extra` vec, a duplicated or out-of-range
        // merchant slot, or a known nested sub-tag in an `extra`
        // vec emits the typed field twice -- a second amount (54)
        // or NMID (slot sub-tag 02) a payer app may honour first-
        // or last-wins, settling a different amount to a different
        // merchant than this crate reads. Parse, validate() and
        // the builder all refuse these shapes; the serializer was
        // the one door without the twin. Repeated unknown nested
        // sub-tags stay legitimate: the nested parser preserves
        // them verbatim.
        let mut seen_slot_tags: Vec<u8> = Vec::new();
        for slot in &self.merchant_accounts {
            if !(TAG_MERCHANT_INFO_START..=TAG_MERCHANT_INFO_END).contains(&slot.tag) {
                return Err(QrisError::InvalidTagValue {
                    tag: slot.tag,
                    value: slot.nmid.clone(),
                    reason: "merchant account slot tag must be within 26-51",
                });
            }
            if seen_slot_tags.contains(&slot.tag) {
                return Err(QrisError::DuplicateTag(slot.tag));
            }
            seen_slot_tags.push(slot.tag);
            for (sub, _) in &slot.extra_sub_tags {
                if matches!(*sub, SUB_TAG_GUID | 0x01 | SUB_TAG_NMID | 0x03) {
                    return Err(QrisError::DuplicateTag(*sub));
                }
            }
        }
        if let Some(ad) = &self.additional_data {
            for (sub, _) in &ad.extra {
                if (SUB_TAG_BILL_NUMBER..=SUB_TAG_PURPOSE).contains(sub) {
                    return Err(QrisError::DuplicateTag(*sub));
                }
            }
        }
        let mut seen_extra_tags: Vec<u8> = Vec::new();
        for (tag, _) in &self.extra {
            let known = matches!(*tag, TAG_PAYLOAD_FORMAT | TAG_INITIATION_METHOD)
                || (TAG_MERCHANT_INFO_START..=TAG_CRC).contains(tag);
            if known || seen_extra_tags.contains(tag) {
                return Err(QrisError::DuplicateTag(*tag));
            }
            seen_extra_tags.push(*tag);
        }

        // Typed-field twin of the same rule, for the fields the
        // money and identity checks above do not cover: a payload
        // with no merchant account, a malformed NMID, a blank
        // provider GUID/PAN/criteria, a malformed currency/MCC/
        // country, an overlong or blank merchant name/city/postal
        // code, or a blank additional-data label serialised with a
        // valid CRC into a QR this crate itself refuses to parse
        // back -- denominated in a currency no reader agrees on,
        // settling to an NMID no acquirer can route, under a name
        // the payer app truncates or reads as absent. Parse,
        // validate() and the builder all refuse these shapes with
        // the error forms mirrored here. A constructed empty
        // additional-data template stays the one deliberate
        // exception: it drops tag 62 below, as the builder
        // normalises it to None, rather than refusing.
        if self.merchant_accounts.is_empty() {
            return Err(QrisError::NoMerchantAccount);
        }
        for slot in &self.merchant_accounts {
            if slot.nmid.is_empty() {
                return Err(QrisError::MissingNmid);
            }
            crate::nmid::NmidInfo::parse(&slot.nmid)?;
            if slot.guid.trim().is_empty() {
                return Err(QrisError::InvalidTagValue {
                    tag: slot.tag,
                    value: String::default(),
                    reason: "merchant account slot is missing its provider GUID (sub-tag 00)",
                });
            }
            for optional in [&slot.merchant_pan, &slot.criteria] {
                if optional.as_deref().is_some_and(|v| v.trim().is_empty()) {
                    return Err(QrisError::InvalidTagValue {
                        tag: slot.tag,
                        value: String::default(),
                        reason: "optional field must not be empty or whitespace-only when set",
                    });
                }
            }
        }
        fn require_typed(
            value: &str,
            tag: u8,
            valid: impl Fn(&str) -> bool,
            reason: &'static str,
        ) -> Result<(), QrisError> {
            if value.is_empty() {
                Err(QrisError::MissingTag(tag))
            } else if valid(value) {
                Ok(())
            } else {
                Err(QrisError::InvalidTagValue {
                    tag,
                    value: value.to_owned(),
                    reason,
                })
            }
        }
        require_typed(
            &self.merchant_category_code,
            TAG_MCC,
            crate::validate::is_valid_mcc,
            "merchant category code must be four decimal digits",
        )?;
        require_typed(
            &self.currency,
            TAG_CURRENCY,
            crate::validate::is_valid_currency,
            "currency must be the three-digit ISO 4217 numeric code",
        )?;
        require_typed(
            &self.country_code,
            TAG_COUNTRY,
            crate::validate::is_valid_country,
            "country code must be two uppercase letters (ISO 3166-1 alpha-2)",
        )?;
        require_typed(
            &self.merchant_name,
            TAG_MERCHANT_NAME,
            crate::validate::is_valid_merchant_name,
            "merchant name must carry visible text and be at most 25 characters",
        )?;
        require_typed(
            &self.merchant_city,
            TAG_MERCHANT_CITY,
            crate::validate::is_valid_merchant_city,
            "merchant city must carry visible text and be at most 15 characters",
        )?;
        if let Some(pc) = &self.postal_code
            && !crate::validate::is_valid_postal_code(pc)
        {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_POSTAL_CODE,
                value: pc.clone(),
                reason: "postal code must be 1-10 visible characters",
            });
        }
        if let Some(ad) = &self.additional_data {
            for field in [
                &ad.bill_number,
                &ad.mobile_number,
                &ad.store_label,
                &ad.loyalty_number,
                &ad.reference_label,
                &ad.customer_label,
                &ad.terminal_label,
                &ad.purpose,
            ] {
                if field.as_deref().is_some_and(|v| v.trim().is_empty()) {
                    return Err(QrisError::InvalidTagValue {
                        tag: TAG_ADDITIONAL_DATA,
                        value: String::default(),
                        reason: "optional field must not be empty or whitespace-only when set",
                    });
                }
            }
        }

        // Total-size twin of the parser cap, checked before
        // building the string: many distinct unknown extras are
        // each field-legal yet sum past the cap, and emitting them
        // minted a CRC-valid QR this crate refuses to parse back
        // and no QR symbol can hold.
        if let Some(e) = crate::validate::total_size_error(self) {
            return Err(e);
        }

        let mut out = String::default();

        // 00: Payload Format Indicator
        out.push_str(&tlv::encode_field(TAG_PAYLOAD_FORMAT, "01")?);
        // 01: Initiation Method
        out.push_str(&tlv::encode_field(
            TAG_INITIATION_METHOD,
            self.initiation.to_wire(),
        )?);

        // 26-51: Merchant Account Info
        for slot in &self.merchant_accounts {
            out.push_str(&slot.to_tlv_string()?);
        }

        // 52: MCC
        out.push_str(&tlv::encode_field(TAG_MCC, &self.merchant_category_code)?);
        // 53: Currency
        out.push_str(&tlv::encode_field(TAG_CURRENCY, &self.currency)?);

        // 54: Amount (dynamic only)
        if let Some(ref a) = self.amount {
            out.push_str(&tlv::encode_field(TAG_AMOUNT, a)?);
        }

        // 55-57: Tip
        if let Some(ref tip) = self.tip {
            match tip {
                Tip::Prompted => {
                    out.push_str(&tlv::encode_field(TAG_TIP_INDICATOR, "01")?);
                }
                Tip::Fixed { amount } => {
                    out.push_str(&tlv::encode_field(TAG_TIP_INDICATOR, "02")?);
                    out.push_str(&tlv::encode_field(TAG_FEE_FIXED, amount)?);
                }
                Tip::Percentage { percent } => {
                    out.push_str(&tlv::encode_field(TAG_TIP_INDICATOR, "03")?);
                    out.push_str(&tlv::encode_field(TAG_FEE_PERCENT, percent)?);
                }
            }
        }

        // 58: Country
        out.push_str(&tlv::encode_field(TAG_COUNTRY, &self.country_code)?);
        // 59: Merchant Name
        out.push_str(&tlv::encode_field(TAG_MERCHANT_NAME, &self.merchant_name)?);
        // 60: Merchant City
        out.push_str(&tlv::encode_field(TAG_MERCHANT_CITY, &self.merchant_city)?);

        // 61: Postal Code
        if let Some(ref pc) = self.postal_code {
            out.push_str(&tlv::encode_field(TAG_POSTAL_CODE, pc)?);
        }

        // 62: Additional Data
        if let Some(ref ad) = self.additional_data
            && !ad.is_empty()
        {
            let nested = ad.to_nested_string()?;
            out.push_str(&tlv::encode_field(TAG_ADDITIONAL_DATA, &nested)?);
        }

        // Extra unknown tags - emit before CRC
        for (t, v) in &self.extra {
            out.push_str(&tlv::encode_field(*t, v)?);
        }

        // 63: CRC (appended by crc::append_crc)
        Ok(crc::append_crc(out))
    }

    // ── Rendering ─────────────────────────────────────────────────────────

    /// Render to a PNG image (`pixel_size × pixel_size`). Requires the `render` feature.
    #[cfg(feature = "render")]
    pub fn to_qr_png(&self, pixel_size: u32) -> Result<Vec<u8>, QrisError> {
        crate::render::to_png(&self.to_qris_string()?, pixel_size)
    }

    /// Render to an SVG string. Requires the `render` feature.
    #[cfg(feature = "render")]
    pub fn to_qr_svg(&self) -> Result<String, QrisError> {
        crate::render::to_svg(&self.to_qris_string()?)
    }

    /// Render to a PNG image with a logo overlaid in the centre. Requires the `render` feature.
    ///
    /// Uses error-correction level H so up to 30% of the QR can be covered by the logo.
    #[cfg(feature = "render")]
    pub fn to_qr_png_with_logo(
        &self,
        pixel_size: u32,
        logo_bytes: &[u8],
    ) -> Result<Vec<u8>, QrisError> {
        crate::render::to_png_with_logo(&self.to_qris_string()?, pixel_size, logo_bytes)
    }

    // ── Validation ────────────────────────────────────────────────────────

    /// Validate that all mandatory fields are present and consistent.
    ///
    /// Returns the first [`QrisError`] found. Use [`crate::validate::validate_all`]
    /// to collect every error at once.
    pub fn validate(&self) -> Result<(), QrisError> {
        crate::validate::validate(self)
    }

    // ── Quick checks ──────────────────────────────────────────────────────

    /// Quickly verify the CRC of a raw QRIS string without full parsing.
    ///
    /// Useful as a pre-filter before calling `parse`.
    pub fn is_valid_crc(input: &str) -> bool {
        input.len() <= MAX_QRIS_PAYLOAD_BYTES && crc::verify(input).is_ok()
    }

    // ── Internal ──────────────────────────────────────────────────────────

    fn from_tlvs(tlvs: Vec<tlv::Tlv>) -> Result<Self, QrisError> {
        // Head of payload: tag 00 (format, always "01") first, tag 01
        // (initiation, "11"/"12") second — the order every producer emits
        // (builder and the real Bank Jatim sticker alike) and the order
        // payer apps read. A missing/wrong format or an unknown initiation
        // used to be skipped/defaulted to Static.
        match tlvs.first() {
            Some(t) if t.tag == TAG_PAYLOAD_FORMAT && t.value == "01" => {}
            Some(t) if t.tag == TAG_PAYLOAD_FORMAT => {
                return Err(QrisError::InvalidTagValue {
                    tag: TAG_PAYLOAD_FORMAT,
                    value: t.value.clone(),
                    reason: "payload format indicator must be \"01\"",
                });
            }
            _ if tlvs.iter().any(|t| t.tag == TAG_PAYLOAD_FORMAT) => {
                return Err(QrisError::InvalidTagValue {
                    tag: TAG_PAYLOAD_FORMAT,
                    value: String::default(),
                    reason: "payload format indicator must be the first tag",
                });
            }
            _ => return Err(QrisError::MissingTag(TAG_PAYLOAD_FORMAT)),
        }
        let initiation = match tlvs.get(1) {
            Some(t) if t.tag == TAG_INITIATION_METHOD => InitiationMethod::from_wire(&t.value)
                .ok_or_else(|| QrisError::InvalidTagValue {
                    tag: TAG_INITIATION_METHOD,
                    value: t.value.clone(),
                    reason: "initiation method must be \"11\" (static) or \"12\" (dynamic)",
                })?,
            _ if tlvs.iter().any(|t| t.tag == TAG_INITIATION_METHOD) => {
                return Err(QrisError::InvalidTagValue {
                    tag: TAG_INITIATION_METHOD,
                    value: String::default(),
                    reason: "initiation method must be the second tag",
                });
            }
            _ => return Err(QrisError::MissingTag(TAG_INITIATION_METHOD)),
        };
        let mut merchant_accounts: Vec<MerchantAccountInfo> = Vec::new();
        let mut merchant_category_code: Option<String> = None;
        let mut currency: Option<String> = None;
        let mut amount: Option<String> = None;
        let mut tip_indicator: Option<String> = None;
        let mut fee_fixed: Option<String> = None;
        let mut fee_percent: Option<String> = None;
        let mut country_code: Option<String> = None;
        let mut merchant_name: Option<String> = None;
        let mut merchant_city: Option<String> = None;
        let mut postal_code: Option<String> = None;
        let mut additional_data: Option<AdditionalData> = None;
        let mut extra: Vec<(u8, String)> = Vec::new();
        let mut seen_tags: Vec<u8> = Vec::new();

        for t in tlvs {
            // A repeated top-level tag is ambiguous: this parser used to keep
            // the last value while another reader (the payer app) may keep
            // the first, so the two sides could disagree on amount, currency
            // or merchant. EMVCo data objects appear at most once; refuse
            // rather than guess which copy the other side honoured.
            if seen_tags.contains(&t.tag) {
                return Err(QrisError::DuplicateTag(t.tag));
            }
            seen_tags.push(t.tag);
            match t.tag {
                TAG_PAYLOAD_FORMAT | TAG_INITIATION_METHOD => {
                    // Validated as the head of the payload above.
                }
                26..=51 => {
                    merchant_accounts.push(MerchantAccountInfo::from_nested(t.tag, &t.value)?);
                }
                TAG_MCC => merchant_category_code = Some(t.value),
                TAG_CURRENCY => currency = Some(t.value),
                TAG_AMOUNT => amount = Some(t.value),
                TAG_TIP_INDICATOR => tip_indicator = Some(t.value),
                TAG_FEE_FIXED => fee_fixed = Some(t.value),
                TAG_FEE_PERCENT => fee_percent = Some(t.value),
                TAG_COUNTRY => country_code = Some(t.value),
                TAG_MERCHANT_NAME => merchant_name = Some(t.value),
                TAG_MERCHANT_CITY => merchant_city = Some(t.value),
                TAG_POSTAL_CODE => postal_code = Some(t.value),
                TAG_ADDITIONAL_DATA => {
                    additional_data = Some(AdditionalData::from_nested(&t.value)?);
                }
                TAG_CRC => {} // consumed by CRC verification, skip
                _ => extra.push((t.tag, t.value)),
            }
        }

        // Mandatory tags refuse when absent instead of defaulting: a
        // missing currency is not assumed IDR (360) and a missing country
        // is not assumed ID — those defaults invented merchant facts a
        // payer app would not see. Empty/malformed values refuse too.
        fn require(
            value: Option<String>,
            tag: u8,
            valid: impl Fn(&str) -> bool,
            reason: &'static str,
        ) -> Result<String, QrisError> {
            let value = value.ok_or(QrisError::MissingTag(tag))?;
            if valid(&value) {
                Ok(value)
            } else {
                Err(QrisError::InvalidTagValue { tag, value, reason })
            }
        }
        let merchant_category_code = require(
            merchant_category_code,
            TAG_MCC,
            crate::validate::is_valid_mcc,
            "merchant category code must be four decimal digits",
        )?;
        let currency = require(
            currency,
            TAG_CURRENCY,
            crate::validate::is_valid_currency,
            "currency must be the three-digit ISO 4217 numeric code",
        )?;
        let country_code = require(
            country_code,
            TAG_COUNTRY,
            crate::validate::is_valid_country,
            "country code must be two uppercase letters (ISO 3166-1 alpha-2)",
        )?;
        let merchant_name = require(
            merchant_name,
            TAG_MERCHANT_NAME,
            crate::validate::is_valid_merchant_name,
            "merchant name must carry visible text and be 1-25 characters",
        )?;
        let merchant_city = require(
            merchant_city,
            TAG_MERCHANT_CITY,
            crate::validate::is_valid_merchant_city,
            "merchant city must carry visible text and be 1-15 characters",
        )?;

        if let Some(pc) = &postal_code
            && !crate::validate::is_valid_postal_code(pc)
        {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_POSTAL_CODE,
                value: pc.clone(),
                reason: "postal code must be 1-10 visible characters",
            });
        }

        if merchant_accounts.is_empty() {
            return Err(QrisError::NoMerchantAccount);
        }
        // Every slot's NMID must actually be an NMID: sub-tag 02 carrying
        // arbitrary text identifies no merchant a payer app can settle to.
        for slot in &merchant_accounts {
            if slot.nmid.is_empty() {
                return Err(QrisError::MissingNmid);
            }
            crate::nmid::NmidInfo::parse(&slot.nmid)?;
        }

        // Amount/initiation consistency: static QR is reusable precisely
        // because it carries no amount, and a dynamic QR without one (or
        // with a zero/malformed one) charges an amount the merchant never
        // stated. Invalid amount strings refuse here, not only in
        // validate() — parse is where callers get protection.
        match (&initiation, &amount) {
            (InitiationMethod::Static, Some(a)) => {
                return Err(QrisError::InvalidTagValue {
                    tag: TAG_AMOUNT,
                    value: a.clone(),
                    reason: "static payload must not carry a transaction amount",
                });
            }
            (InitiationMethod::Dynamic, None) => {
                return Err(QrisError::MissingTag(TAG_AMOUNT));
            }
            (_, Some(a)) => {
                if !crate::amount::is_valid_wire_amount(a) || crate::amount::parse_amount(a)? == 0 {
                    return Err(QrisError::InvalidAmount(a.clone()));
                }
            }
            (_, None) => {}
        }

        // Build Tip from indicator + detail tags. Every pairing other
        // than 01/none, 02/fixed, 03/percent is ambiguous — an orphan or
        // mismatched fee tag is applied by one reader and ignored by
        // another, so the totals disagree. Unknown indicators refuse
        // instead of reading as "no tip"; "01" is consumer-prompted.
        fn invalid_tip(value: &str, reason: &'static str) -> QrisError {
            QrisError::InvalidTagValue {
                tag: TAG_TIP_INDICATOR,
                value: value.to_string(),
                reason,
            }
        }
        let tip = match (tip_indicator.as_deref(), fee_fixed, fee_percent) {
            (None, None, None) => None,
            (None, Some(_), _) | (None, _, Some(_)) => {
                return Err(invalid_tip(
                    "",
                    "fee detail tag (56/57) without a tip indicator (55)",
                ));
            }
            (Some("01"), None, None) => Some(Tip::Prompted),
            (Some("01"), _, _) => {
                return Err(invalid_tip(
                    "01",
                    "consumer-prompted tip must not carry a fee detail tag",
                ));
            }
            (Some("02"), Some(amount), None) => {
                // Same overflow rule as tag 54: a wire-digit fee past
                // u64::MAX re-parses to an error downstream (or a
                // truncated payer fee), so refuse it here.
                if !crate::amount::is_valid_wire_amount(&amount)
                    || crate::amount::parse_amount(&amount).is_err()
                {
                    return Err(QrisError::InvalidAmount(amount));
                }
                Some(Tip::Fixed { amount })
            }
            (Some("02"), None, _) => return Err(QrisError::IncompleteTip),
            (Some("02"), Some(_), Some(_)) => {
                return Err(invalid_tip(
                    "02",
                    "fixed-fee indicator with a percentage detail tag",
                ));
            }
            (Some("03"), None, Some(percent)) => {
                if !crate::amount::is_valid_wire_percent(&percent) {
                    return Err(QrisError::InvalidAmount(percent));
                }
                Some(Tip::Percentage { percent })
            }
            (Some("03"), _, None) => return Err(QrisError::IncompleteTip),
            (Some("03"), Some(_), Some(_)) => {
                return Err(invalid_tip(
                    "03",
                    "percentage-fee indicator with a fixed detail tag",
                ));
            }
            (Some(other), _, _) => {
                return Err(invalid_tip(
                    other,
                    "tip indicator must be \"01\", \"02\" or \"03\"",
                ));
            }
        };

        Ok(Self {
            initiation,
            merchant_accounts,
            merchant_category_code,
            currency,
            amount,
            tip,
            country_code,
            merchant_name,
            merchant_city,
            postal_code,
            additional_data,
            extra,
        })
    }
}

/// Returns `true` only if `s` is a structurally valid QRIS payload —
/// the same strictness as [`QrisPayload::parse`], as a boolean.
///
/// This used to check the CRC alone, so a string with a correct checksum
/// but no merchant account (or a duplicated amount tag) reported "valid".
/// For the cheap checksum-only pre-filter, use
/// [`QrisPayload::is_valid_crc`].
///
/// # Examples
///
/// ```
/// use qris_core::is_valid_qris;
/// assert!(!is_valid_qris("corrupted"));
/// ```
pub fn is_valid_qris(s: &str) -> bool {
    QrisPayload::parse(s).is_ok()
}

#[cfg(test)]
#[path = "payload_tests.rs"]
mod tests;
