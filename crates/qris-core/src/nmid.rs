//! NMID (National Merchant Identifier) parsing and inspection.
//!
//! An NMID follows the format:
//! ```text
//! ID  <4-digit acquirer code>  <variable-length merchant number>
//! ^^  ^^^^^^^^^^^^^^^^^^^^   ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
//! 2    4                      ≥ 1 (typically 9–13 digits)
//! ```
//! Example: `"ID1020001234567"` → country `"ID"`, acquirer `"1020"`, merchant `"001234567"`.

use crate::error::QrisError;

/// Parsed components of a QRIS NMID string.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NmidInfo {
    /// Country code prefix — always `"ID"` for Indonesian QRIS.
    pub country_code: String,
    /// 4-digit acquirer (payment provider) code.
    pub acquirer_code: String,
    /// Variable-length merchant number (the remainder of the NMID).
    pub merchant_number: String,
    /// The full NMID string as originally supplied.
    pub raw: String,
}

impl NmidInfo {
    /// Parse an NMID string into its component parts.
    ///
    /// # Errors
    /// Returns [`QrisError::InvalidNmid`] if the string is shorter than 7 bytes,
    /// does not start with `"ID"`, or the acquirer/merchant segments are not
    /// all ASCII digits. Malformed input — including multibyte characters
    /// straddling the segment boundaries — is an error, never a panic.
    ///
    /// # Examples
    ///
    /// ```
    /// use qris_core::nmid::NmidInfo;
    ///
    /// let info = NmidInfo::parse("ID1020001234567").unwrap();
    /// assert_eq!(info.country_code, "ID");
    /// assert_eq!(info.acquirer_code, "1020");
    /// assert_eq!(info.merchant_number, "001234567");
    /// ```
    pub fn parse(nmid: &str) -> Result<Self, QrisError> {
        // Validate on bytes before slicing: the format is pure ASCII
        // ("ID" + 4-digit acquirer + digit merchant number), and slicing
        // [..2]/[2..6] first panicked when a multibyte character
        // straddled those boundaries. Minimum: 2 + 4 + 1 merchant digit.
        let bytes = nmid.as_bytes();
        if bytes.len() < 7 || &bytes[..2] != b"ID" || !bytes[2..].iter().all(|b| b.is_ascii_digit())
        {
            return Err(QrisError::InvalidNmid(nmid.to_string()));
        }

        // All-ASCII past this point, so every byte index is a char boundary.
        let country_code = &nmid[..2];
        let acquirer_code = &nmid[2..6];
        let merchant_number = &nmid[6..];

        Ok(Self {
            country_code: country_code.to_string(),
            acquirer_code: acquirer_code.to_string(),
            merchant_number: merchant_number.to_string(),
            raw: nmid.to_string(),
        })
    }

    /// Returns `true` if `other` shares the same acquirer code.
    pub fn same_acquirer(&self, other: &Self) -> bool {
        self.acquirer_code == other.acquirer_code
    }
}

/// Returns `true` if two `QrisPayload`s refer to the same merchant (same NMID in slot 0).
///
/// Convenience function — equivalent to comparing `payload_a.nmid() == payload_b.nmid()`.
pub fn same_merchant(nmid_a: &str, nmid_b: &str) -> bool {
    nmid_a == nmid_b
}

#[cfg(test)]
#[path = "nmid_tests.rs"]
mod tests;
