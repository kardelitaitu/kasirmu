//! Fluent builder for constructing [`QrisPayload`] from scratch.

use crate::{
    error::QrisError,
    merchant::{AdditionalData, MerchantAccountInfo},
    payload::{QrisPayload, Tip},
    tag::*,
};

/// Fluent builder for a [`QrisPayload`].
///
/// ## Minimal dynamic QR
///
/// ```rust
/// use qris_core::QrisBuilder;
///
/// let payload = QrisBuilder::new()
///     .nmid("ID1020001234567")
///     .merchant_name("Warung Sayur Bu Sugeng")
///     .merchant_city("Kab. Demak")
///     .merchant_category_code("5812")
///     .amount("50000")
///     .build()
///     .unwrap();
///
/// println!("{}", payload.to_qris_string()?);
/// # Ok::<(), qris_core::QrisError>(())
/// ```
#[derive(Debug, Default)]
pub struct QrisBuilder {
    // Merchant account slot 0. Its tag is part of the slot's identity
    // (51 = QRIS aggregator, 26-45 = dedicated acquirers), so
    // from_payload carries it through instead of renumbering the
    // primary slot to 26; a fresh builder defaults to 26.
    primary_slot_tag: Option<u8>,
    nmid: Option<String>,
    guid: Option<String>,
    merchant_pan: Option<String>,
    criteria: Option<String>,
    // Unknown sub-tags of slot 0, carried through from_payload
    extra_sub_tags: Vec<(u8, String)>,
    extra_accounts: Vec<MerchantAccountInfo>,

    // Payment / transaction fields
    merchant_category_code: Option<String>,
    currency: Option<String>,
    amount: Option<String>,
    tip: Option<Tip>,

    // Merchant identity
    country_code: Option<String>,
    merchant_name: Option<String>,
    merchant_city: Option<String>,
    postal_code: Option<String>,

    // Additional data (tag 62)
    additional_data: AdditionalData,

    // Unknown pass-through tags
    extra: Vec<(u8, String)>,
}

impl QrisBuilder {
    /// Create an empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Pre-fill the builder from an existing [`QrisPayload`] for mutation.
    pub fn from_payload(mut p: QrisPayload) -> Self {
        let (primary_slot_tag, nmid, guid, merchant_pan, criteria, extra_sub_tags, extra_accounts) =
            if !p.merchant_accounts.is_empty() {
                let first = p.merchant_accounts.remove(0);
                (
                    Some(first.tag),
                    Some(first.nmid),
                    Some(first.guid),
                    first.merchant_pan,
                    first.criteria,
                    first.extra_sub_tags,
                    p.merchant_accounts,
                )
            } else {
                (None, None, None, None, None, Vec::new(), Vec::new())
            };

        Self {
            primary_slot_tag,
            nmid,
            guid,
            merchant_pan,
            criteria,
            extra_sub_tags,
            extra_accounts,
            merchant_category_code: Some(p.merchant_category_code),
            currency: Some(p.currency),
            amount: p.amount,
            tip: p.tip,
            country_code: Some(p.country_code),
            merchant_name: Some(p.merchant_name),
            merchant_city: Some(p.merchant_city),
            postal_code: p.postal_code,
            additional_data: p.additional_data.unwrap_or_default(),
            extra: p.extra,
        }
    }

    // ── Required fields ──────────────────────────────────────────────────

    /// Set the NMID (National Merchant Identifier), e.g. `"ID1020001234567"`.
    ///
    /// This is the primary merchant identifier and is **required** by `build`.
    pub fn nmid(mut self, nmid: impl Into<String>) -> Self {
        self.nmid = Some(nmid.into());
        self
    }

    /// Set the Merchant Name (tag 59). **Required** by `build`.
    pub fn merchant_name(mut self, name: impl Into<String>) -> Self {
        self.merchant_name = Some(name.into());
        self
    }

    /// Set the Merchant City (tag 60). **Required** by `build`.
    pub fn merchant_city(mut self, city: impl Into<String>) -> Self {
        self.merchant_city = Some(city.into());
        self
    }

    /// Set the Merchant Category Code (tag 52). **Required** by `build`.
    pub fn merchant_category_code(mut self, mcc: impl Into<String>) -> Self {
        self.merchant_category_code = Some(mcc.into());
        self
    }

    // ── Optional fields ──────────────────────────────────────────────────

    /// Override the provider GUID (default: `"ID.CO.QRIS.WWW"`).
    pub fn guid(mut self, guid: impl Into<String>) -> Self {
        self.guid = Some(guid.into());
        self
    }

    /// Set the Merchant PAN / Account Number (sub-tag `01` in slot 0).
    pub fn merchant_pan(mut self, pan: impl Into<String>) -> Self {
        self.merchant_pan = Some(pan.into());
        self
    }

    /// Set the Merchant Criteria (sub-tag `03` in slot 0, e.g. `"UKE"`, `"UME"`, `"UBE"`).
    pub fn criteria(mut self, criteria: impl Into<String>) -> Self {
        self.criteria = Some(criteria.into());
        self
    }

    /// Add an additional Merchant Account Information slot (a tag in 26–51 distinct
    /// from the primary slot, which is 26 unless carried from a payload) for multi-acquirer setups.
    pub fn extra_merchant_account(mut self, account: MerchantAccountInfo) -> Self {
        self.extra_accounts.push(account);
        self
    }

    /// Set the Transaction Amount (tag 54).
    ///
    /// Setting an amount automatically switches the payload to **Dynamic** mode.
    pub fn amount(mut self, amount: impl Into<String>) -> Self {
        self.amount = Some(amount.into());
        self
    }

    /// Remove the transaction amount (switch back to Static mode).
    pub fn clear_amount(mut self) -> Self {
        self.amount = None;
        self.tip = None;
        self
    }

    /// Set a fixed convenience fee (tag 55 = `"02"`, tag 56 = `fee`).
    pub fn tip_fixed(mut self, fee: impl Into<String>) -> Self {
        self.tip = Some(Tip::Fixed { amount: fee.into() });
        self
    }

    /// Set a percentage convenience fee (tag 55 = `"03"`, tag 57 = `percent`).
    ///
    /// `percent` should be a decimal string such as `"2.5"`.
    pub fn tip_percent(mut self, percent: impl Into<String>) -> Self {
        self.tip = Some(Tip::Percentage {
            percent: percent.into(),
        });
        self
    }

    /// Set a consumer-prompted tip (tag 55 = `"01"`, no detail tag).
    pub fn tip_prompted(mut self) -> Self {
        self.tip = Some(Tip::Prompted);
        self
    }

    /// Clear the convenience fee block.
    pub fn clear_tip(mut self) -> Self {
        self.tip = None;
        self
    }

    /// Override the Country Code (tag 58, default: `"ID"`).
    pub fn country_code(mut self, code: impl Into<String>) -> Self {
        self.country_code = Some(code.into());
        self
    }

    /// Override the Transaction Currency (tag 53, default: `"360"` = IDR).
    pub fn currency(mut self, code: impl Into<String>) -> Self {
        self.currency = Some(code.into());
        self
    }

    /// Set the Postal Code (tag 61, optional).
    pub fn postal_code(mut self, code: impl Into<String>) -> Self {
        self.postal_code = Some(code.into());
        self
    }

    // ── Additional Data (tag 62) convenience setters ─────────────────────

    /// Set the Bill Number (sub-tag 01 inside tag 62).
    pub fn bill_number(mut self, v: impl Into<String>) -> Self {
        self.additional_data.bill_number = Some(v.into());
        self
    }
    /// Set the Mobile Number (sub-tag 02 inside tag 62).
    pub fn mobile_number(mut self, v: impl Into<String>) -> Self {
        self.additional_data.mobile_number = Some(v.into());
        self
    }
    /// Set the Store Label (sub-tag 03 inside tag 62).
    pub fn store_label(mut self, v: impl Into<String>) -> Self {
        self.additional_data.store_label = Some(v.into());
        self
    }
    /// Set the Loyalty Number (sub-tag 04 inside tag 62).
    pub fn loyalty_number(mut self, v: impl Into<String>) -> Self {
        self.additional_data.loyalty_number = Some(v.into());
        self
    }
    /// Set the Reference Label (sub-tag 05 inside tag 62).
    pub fn reference_label(mut self, v: impl Into<String>) -> Self {
        self.additional_data.reference_label = Some(v.into());
        self
    }
    /// Set the Customer Label (sub-tag 06 inside tag 62).
    pub fn customer_label(mut self, v: impl Into<String>) -> Self {
        self.additional_data.customer_label = Some(v.into());
        self
    }
    /// Set the Terminal Label (sub-tag 07 inside tag 62).
    pub fn terminal_label(mut self, v: impl Into<String>) -> Self {
        self.additional_data.terminal_label = Some(v.into());
        self
    }
    /// Set the Purpose of Transaction (sub-tag 08 inside tag 62).
    pub fn purpose(mut self, v: impl Into<String>) -> Self {
        self.additional_data.purpose = Some(v.into());
        self
    }

    // ── Build ─────────────────────────────────────────────────────────────

    /// Validate, serialise, and return a [`QrisPayload`] with a correct CRC.
    ///
    /// # Errors
    /// - [`QrisError::MissingNmid`] — `nmid` not set
    /// - [`QrisError::InvalidNmid`] — `nmid` is not `ID<4-digit acquirer><digits>`
    /// - [`QrisError::MissingTag`] — `merchant_name`, `merchant_city`, or `mcc` not set
    /// - [`QrisError::InvalidTagValue`] — malformed MCC/currency/country, or
    ///   merchant name/city past the EMVCo 25/15-character caps (refused,
    ///   never silently truncated)
    /// - [`QrisError::InvalidAmount`] — amount string is not a valid decimal
    /// - [`QrisError::TooLong`] — the built payload's wire form would
    ///   exceed the total-size cap the parser refuses
    pub fn build(mut self) -> Result<QrisPayload, QrisError> {
        let (nmid, merchant_name, merchant_city, merchant_category_code) =
            self.take_required_fields()?;
        self.validate_optional_and_typed(&merchant_name, &nmid)?;
        self.validate_extra_accounts()?;
        self.validate_extra_vecs(&nmid)?;
        self.validate_amount_and_tip()?;
        let initiation = if self.amount.is_some() {
            InitiationMethod::Dynamic
        } else {
            InitiationMethod::Static
        };

        let guid = self.guid.unwrap_or_else(|| "ID.CO.QRIS.WWW".to_string());
        let currency = self.currency.unwrap_or_else(|| "360".to_string());
        let country_code = self.country_code.unwrap_or_else(|| "ID".to_string());

        let mut merchant_accounts = vec![MerchantAccountInfo {
            tag: self.primary_slot_tag.unwrap_or(TAG_MERCHANT_INFO_START),
            guid,
            merchant_pan: self.merchant_pan,
            nmid,
            criteria: self.criteria,
            extra_sub_tags: self.extra_sub_tags,
        }];
        merchant_accounts.extend(self.extra_accounts);

        let additional_data = if self.additional_data.is_empty() {
            None
        } else {
            Some(self.additional_data)
        };

        let payload = QrisPayload {
            initiation,
            merchant_accounts,
            merchant_category_code,
            currency,
            amount: self.amount,
            tip: self.tip,
            country_code,
            merchant_name,
            merchant_city,
            postal_code: self.postal_code,
            additional_data,
            extra: self.extra,
        };
        // Total-size twin of the parser cap: extras carried through
        // from_payload can sum past the cap while each field is
        // legal, and build() must not return a payload that cannot
        // re-parse.
        if let Some(e) = crate::validate::total_size_error(&payload) {
            return Err(e);
        }
        Ok(payload)
    }

    fn take_required_fields(&mut self) -> Result<(String, String, String, String), QrisError> {
        // Empty strings are missing values, and malformed MCC/currency/
        // country would build payloads the strict parser (and scanners)
        // refuse — refuse them here, where the caller can fix the input.
        let nmid = self
            .nmid
            .take()
            .filter(|v| !v.is_empty())
            .ok_or(QrisError::MissingNmid)?;
        let merchant_name = self
            .merchant_name
            .take()
            .filter(|v| !v.is_empty())
            .ok_or(QrisError::MissingTag(TAG_MERCHANT_NAME))?;
        let merchant_city = self
            .merchant_city
            .take()
            .filter(|v| !v.is_empty())
            .ok_or(QrisError::MissingTag(TAG_MERCHANT_CITY))?;
        let merchant_category_code = self
            .merchant_category_code
            .take()
            .filter(|v| !v.is_empty())
            .ok_or(QrisError::MissingTag(TAG_MCC))?;
        crate::nmid::NmidInfo::parse(&nmid)?;
        let primary_slot_tag = self.primary_slot_tag.unwrap_or(TAG_MERCHANT_INFO_START);
        if !(TAG_MERCHANT_INFO_START..=TAG_MERCHANT_INFO_END).contains(&primary_slot_tag) {
            return Err(QrisError::InvalidTagValue {
                tag: primary_slot_tag,
                value: nmid.clone(),
                reason: "merchant account slot tag must be within 26-51",
            });
        }
        if !crate::validate::is_valid_merchant_name(&merchant_name) {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_MERCHANT_NAME,
                value: merchant_name,
                reason: "merchant name must carry visible text and be at most 25 characters",
            });
        }
        if !crate::validate::is_valid_merchant_city(&merchant_city) {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_MERCHANT_CITY,
                value: merchant_city,
                reason: "merchant city must carry visible text and be at most 15 characters",
            });
        }
        if !crate::validate::is_valid_mcc(&merchant_category_code) {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_MCC,
                value: merchant_category_code,
                reason: "merchant category code must be four decimal digits",
            });
        }
        if let Some(ref c) = self.currency
            && !crate::validate::is_valid_currency(c)
        {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_CURRENCY,
                value: c.clone(),
                reason: "currency must be the three-digit ISO 4217 numeric code",
            });
        }
        if let Some(ref c) = self.country_code
            && !crate::validate::is_valid_country(c)
        {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_COUNTRY,
                value: c.clone(),
                reason: "country code must be two uppercase letters (ISO 3166-1 alpha-2)",
            });
        }
        if let Some(ref g) = self.guid
            && g.trim().is_empty()
        {
            return Err(QrisError::InvalidTagValue {
                tag: primary_slot_tag,
                value: g.clone(),
                reason: "merchant account slot is missing its provider GUID (sub-tag 00)",
            });
        }
        Ok((nmid, merchant_name, merchant_city, merchant_category_code))
    }

    fn validate_optional_and_typed(
        &self,
        merchant_name: &str,
        nmid: &str,
    ) -> Result<(), QrisError> {
        // Optional fields set to "" are missing values, not values: they
        // used to emit empty sub-tags a reader cannot distinguish from
        // absent. Refuse where the caller can fix the input.
        fn refuse_empty(value: &Option<String>, tag: u8) -> Result<(), QrisError> {
            match value {
                Some(v) if v.trim().is_empty() => Err(QrisError::InvalidTagValue {
                    tag,
                    value: v.clone(),
                    reason: "optional field must not be empty or whitespace-only when set",
                }),
                _ => Ok(()),
            }
        }
        fn refuse_display_control(tag: u8, value: &str) -> Result<(), QrisError> {
            // Shared with parse/validate()/the serializer: no free-text
            // value may carry control, bidi-override or invisible
            // format characters (see validate::contains_display_control).
            match crate::validate::display_control_error(tag, value) {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
        fn refuse_unemittable(tag: u8, value: &str) -> Result<(), QrisError> {
            // Shared with validate(): tag and value byte length must
            // each fit the two-digit wire fields, or the built
            // payload cannot be serialised at all.
            match crate::validate::unemittable_error(tag, value) {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
        let primary_slot_tag = self.primary_slot_tag.unwrap_or(TAG_MERCHANT_INFO_START);
        refuse_empty(&self.merchant_pan, primary_slot_tag)?;
        refuse_empty(&self.criteria, primary_slot_tag)?;
        if let Some(pc) = &self.postal_code
            && !crate::validate::is_valid_postal_code(pc)
        {
            return Err(QrisError::InvalidTagValue {
                tag: TAG_POSTAL_CODE,
                value: pc.clone(),
                reason: "postal code must be 1-10 visible characters",
            });
        }
        for field in [
            &self.additional_data.bill_number,
            &self.additional_data.mobile_number,
            &self.additional_data.store_label,
            &self.additional_data.loyalty_number,
            &self.additional_data.reference_label,
            &self.additional_data.customer_label,
            &self.additional_data.terminal_label,
            &self.additional_data.purpose,
        ] {
            refuse_empty(field, TAG_ADDITIONAL_DATA)?;
        }

        // Typed fields get the serializer's 99-BYTE ceiling too, not
        // just their shape/character caps: a 25-char merchant name
        // of four-byte chars is 100 bytes, GUID/PAN/NMID/criteria
        // and the additional-data labels have no byte cap in their
        // shape checks, and nested_overflow_error suppresses itself
        // when a sub-tag is itself unemittable.
        refuse_unemittable(TAG_MERCHANT_NAME, merchant_name)?;
        if let Some(g) = &self.guid {
            refuse_unemittable(SUB_TAG_GUID, g)?;
            refuse_display_control(SUB_TAG_GUID, g)?;
        }
        if let Some(pan) = &self.merchant_pan {
            refuse_unemittable(0x01, pan)?;
            refuse_display_control(0x01, pan)?;
        }
        refuse_unemittable(SUB_TAG_NMID, nmid)?;
        if let Some(criteria) = &self.criteria {
            refuse_unemittable(0x03, criteria)?;
            refuse_display_control(0x03, criteria)?;
        }
        for (sub, field) in [
            (SUB_TAG_BILL_NUMBER, &self.additional_data.bill_number),
            (SUB_TAG_MOBILE_NUMBER, &self.additional_data.mobile_number),
            (SUB_TAG_STORE_LABEL, &self.additional_data.store_label),
            (SUB_TAG_LOYALTY_NUMBER, &self.additional_data.loyalty_number),
            (
                SUB_TAG_REFERENCE_LABEL,
                &self.additional_data.reference_label,
            ),
            (SUB_TAG_CUSTOMER_LABEL, &self.additional_data.customer_label),
            (SUB_TAG_TERMINAL_LABEL, &self.additional_data.terminal_label),
            (SUB_TAG_PURPOSE, &self.additional_data.purpose),
        ] {
            if let Some(value) = field {
                refuse_unemittable(sub, value)?;
                refuse_display_control(sub, value)?;
            }
        }
        Ok(())
    }

    fn validate_extra_accounts(&self) -> Result<(), QrisError> {
        // Extra merchant accounts are emitted unchecked no longer: a bad
        // NMID, missing GUID, duplicate/reserved slot tag, or a known
        // sub-tag smuggled through extra_sub_tags would build a payload
        // strict parse refuses — or that settles to the wrong merchant.
        let primary_slot_tag = self.primary_slot_tag.unwrap_or(TAG_MERCHANT_INFO_START);
        let mut extra_tags: Vec<u8> = Vec::new();
        for account in &self.extra_accounts {
            if !(TAG_MERCHANT_INFO_START..=TAG_MERCHANT_INFO_END).contains(&account.tag)
                || account.tag == primary_slot_tag
                || extra_tags.contains(&account.tag)
            {
                return Err(QrisError::InvalidTagValue {
                    tag: account.tag,
                    value: account.nmid.clone(),
                    reason: "extra merchant account tag must be unique, distinct from the primary slot, and within 26-51",
                });
            }
            extra_tags.push(account.tag);
            if account.guid.trim().is_empty() {
                return Err(QrisError::InvalidTagValue {
                    tag: account.tag,
                    value: account.guid.clone(),
                    reason: "merchant account slot is missing its provider GUID (sub-tag 00)",
                });
            }
            crate::nmid::NmidInfo::parse(&account.nmid)?;
            refuse_empty(&account.merchant_pan, account.tag)?;
            refuse_empty(&account.criteria, account.tag)?;
            refuse_unemittable(SUB_TAG_GUID, &account.guid)?;
            refuse_display_control(SUB_TAG_GUID, &account.guid)?;
            if let Some(pan) = &account.merchant_pan {
                refuse_unemittable(0x01, pan)?;
                refuse_display_control(0x01, pan)?;
            }
            refuse_unemittable(SUB_TAG_NMID, &account.nmid)?;
            if let Some(criteria) = &account.criteria {
                refuse_unemittable(0x03, criteria)?;
                refuse_display_control(0x03, criteria)?;
            }
            if account
                .extra_sub_tags
                .iter()
                .any(|(t, _)| matches!(*t, SUB_TAG_GUID | 0x01 | SUB_TAG_NMID | 0x03))
            {
                return Err(QrisError::DuplicateTag(account.tag));
            }
            for (t, v) in &account.extra_sub_tags {
                refuse_unemittable(*t, v)?;
                refuse_display_control(*t, v)?;
            }
            let mut slot_fields: Vec<(u8, &str)> = vec![(SUB_TAG_GUID, &account.guid)];
            if let Some(pan) = &account.merchant_pan {
                slot_fields.push((0x01, pan));
            }
            slot_fields.push((SUB_TAG_NMID, &account.nmid));
            if let Some(criteria) = &account.criteria {
                slot_fields.push((0x03, criteria));
            }
            slot_fields.extend(
                account
                    .extra_sub_tags
                    .iter()
                    .map(|(t, value)| (*t, value.as_str())),
            );
            refuse_nested_overflow(account.tag, &slot_fields)?;
        }
        Ok(())
    }

    fn validate_extra_vecs(&self, nmid: &str) -> Result<(), QrisError> {
        // The extra vecs carried through from_payload were emitted
        // unchecked, unlike validate(): a known tag there duplicates
        // the typed field (a second amount 54 after the real one --
        // first-vs-last ambiguous for the payer, refused by strict
        // parse), a repeated unknown tag likewise fails re-parse, and
        // a tag past 99 cannot be emitted at all. Slot 0 unknown
        // sub-tags are now preserved instead of silently dropped, so
        // they get the same known/unemittable refusal as extra slots,
        // as do additional-data extra sub-tags.
        for (t, v) in &self.extra_sub_tags {
            if matches!(*t, SUB_TAG_GUID | 0x01 | SUB_TAG_NMID | 0x03) {
                return Err(QrisError::DuplicateTag(*t));
            }
            refuse_unemittable(*t, v)?;
            refuse_display_control(*t, v)?;
        }
        for (t, v) in &self.additional_data.extra {
            if (SUB_TAG_BILL_NUMBER..=SUB_TAG_PURPOSE).contains(t) {
                return Err(QrisError::DuplicateTag(*t));
            }
            refuse_unemittable(*t, v)?;
            refuse_display_control(*t, v)?;
        }
        let primary_slot_tag = self.primary_slot_tag.unwrap_or(TAG_MERCHANT_INFO_START);
        // Nested aggregates: slot 0 and tag 62 must each fit their
        // outer two-digit length as a whole, not just per sub-tag.
        {
            let mut slot_fields: Vec<(u8, &str)> = vec![(
                SUB_TAG_GUID,
                self.guid.as_deref().unwrap_or("ID.CO.QRIS.WWW"),
            )];
            if let Some(pan) = &self.merchant_pan {
                slot_fields.push((0x01, pan));
            }
            slot_fields.push((SUB_TAG_NMID, nmid));
            if let Some(criteria) = &self.criteria {
                slot_fields.push((0x03, criteria));
            }
            slot_fields.extend(
                self.extra_sub_tags
                    .iter()
                    .map(|(t, value)| (*t, value.as_str())),
            );
            refuse_nested_overflow(primary_slot_tag, &slot_fields)?;
        }
        {
            let mut ad_fields: Vec<(u8, &str)> = Vec::new();
            for (sub, field) in [
                (SUB_TAG_BILL_NUMBER, &self.additional_data.bill_number),
                (SUB_TAG_MOBILE_NUMBER, &self.additional_data.mobile_number),
                (SUB_TAG_STORE_LABEL, &self.additional_data.store_label),
                (SUB_TAG_LOYALTY_NUMBER, &self.additional_data.loyalty_number),
                (
                    SUB_TAG_REFERENCE_LABEL,
                    &self.additional_data.reference_label,
                ),
                (SUB_TAG_CUSTOMER_LABEL, &self.additional_data.customer_label),
                (SUB_TAG_TERMINAL_LABEL, &self.additional_data.terminal_label),
                (SUB_TAG_PURPOSE, &self.additional_data.purpose),
            ] {
                if let Some(value) = field {
                    ad_fields.push((sub, value));
                }
            }
            ad_fields.extend(
                self.additional_data
                    .extra
                    .iter()
                    .map(|(t, value)| (*t, value.as_str())),
            );
            refuse_nested_overflow(TAG_ADDITIONAL_DATA, &ad_fields)?;
        }
        let mut seen_extra_tags: Vec<u8> = Vec::new();
        for (t, v) in &self.extra {
            let known = matches!(*t, TAG_PAYLOAD_FORMAT | TAG_INITIATION_METHOD)
                || (TAG_MERCHANT_INFO_START..=TAG_CRC).contains(t);
            if known || seen_extra_tags.contains(t) {
                return Err(QrisError::DuplicateTag(*t));
            }
            seen_extra_tags.push(*t);
            refuse_unemittable(*t, v)?;
            refuse_display_control(*t, v)?;
        }
        Ok(())
    }

    fn validate_amount_and_tip(&self) -> Result<(), QrisError> {
        // Validate amount/tip strings in wire format, so builder output
        // always satisfies the strict parser.
        if let Some(ref a) = self.amount
            && (!crate::amount::is_valid_wire_amount(a) || crate::amount::parse_amount(a)? == 0)
        {
            return Err(QrisError::InvalidAmount(a.clone()));
        }
        match &self.tip {
            // Overflow past u64::MAX refuses too, mirroring the
            // tag-54 amount rule above and the parser.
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
        // Leading zeros keep amount/tip values in range at any
        // length, so their shape checks do not bound byte length.
        if let Some(a) = &self.amount {
            refuse_unemittable(TAG_AMOUNT, a)?;
        }
        match &self.tip {
            Some(Tip::Fixed { amount }) => refuse_unemittable(TAG_FEE_FIXED, amount)?,
            Some(Tip::Percentage { percent }) => refuse_unemittable(TAG_FEE_PERCENT, percent)?,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "builder_tests.rs"]
mod tests;

fn refuse_empty(value: &Option<String>, tag: u8) -> Result<(), QrisError> {
    match value {
        Some(v) if v.is_empty() => Err(QrisError::InvalidTagValue {
            tag,
            value: v.clone(),
            reason: "optional field must not be empty when set",
        }),
        _ => Ok(()),
    }
}
fn refuse_display_control(tag: u8, value: &str) -> Result<(), QrisError> {
    // Shared with parse/validate()/the serializer: no free-text
    // value may carry control, bidi-override or invisible
    // format characters (see validate::contains_display_control).
    match crate::validate::display_control_error(tag, value) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
fn refuse_unemittable(tag: u8, value: &str) -> Result<(), QrisError> {
    // Shared with validate(): tag and value byte length must
    // each fit the two-digit wire fields, or the built
    // payload cannot be serialised at all.
    match crate::validate::unemittable_error(tag, value) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
fn refuse_nested_overflow(outer_tag: u8, fields: &[(u8, &str)]) -> Result<(), QrisError> {
    match crate::validate::nested_overflow_error(outer_tag, fields) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
