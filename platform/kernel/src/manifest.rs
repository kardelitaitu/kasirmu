/*
last audited 25-07-26 by RSA-Agent (platform-kernel slice B: manifest verified)
crate: platform-kernel | status: SAFE | lint: CLEAN
findings: clean manifest parsing/validation mirroring the formal JSON Schema (kebab-case id, semver, dependency and permission declarations); unwraps test-only (line 206+ verified)
next: none | perf: N/A
*/
//! Module manifest — JSON metadata file for every module.
//!
//! The manifest defines a module's identity, version, dependencies,
//! and required permissions. It is used by tooling for scaffolding,
//! documentation generation, and dependency analysis.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::error::KernelError;

/// Module manifest metadata.
///
/// Every module in kasir.mu must have a `manifest.json` at its root.
/// This struct mirrors the formal JSON Schema at
/// `docs/specs/module-manifest.schema.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleManifest {
    /// Stable unique identifier (kebab-case, e.g. `"sales"`).
    pub id: String,

    /// Human-readable display name (e.g. `"Sales"`).
    pub name: String,

    /// Semantic version string (e.g. `"1.0.0"`).
    pub version: String,

    /// Human-readable description of what this module provides.
    #[serde(default)]
    pub description: String,

    /// Module author name or organization.
    #[serde(default)]
    pub author: String,

    /// Module IDs that this module depends on.
    #[serde(default)]
    pub dependencies: Vec<String>,

    /// Permission strings required by this module (e.g. `["sales:void"]`).
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Capabilities required by this module (e.g. `["read:inventory"]`).
    ///
    /// Phase 2 vocabulary — see `platform/kernel/src/capability.rs`. A module
    /// must be explicitly granted each one or boot fails.
    #[serde(default)]
    pub capabilities: Vec<String>,

    /// Optional database namespace prefix (e.g. `"plugin_<id>_"`).
    #[serde(default)]
    pub database_namespace: String,
}

impl ModuleManifest {
    /// Parse a `ModuleManifest` from a JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::ManifestParseError`] if the JSON is invalid
    /// or a required field is missing.
    pub fn from_json(json: &str) -> Result<Self, KernelError> {
        serde_json::from_str::<ModuleManifest>(json).map_err(|e| KernelError::ManifestParseError {
            module: "<unknown>".into(),
            message: e.to_string(),
        })
    }

    /// Load a manifest from a `manifest.json` file on disk.
    ///
    /// Reads the file, parses it, and calls [`validate()`](Self::validate).
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::ManifestParseError`] if the file cannot be
    /// read, parsed, or validated.
    pub fn load_from_file(path: &Path) -> Result<Self, KernelError> {
        let content =
            std::fs::read_to_string(path).map_err(|e| KernelError::ManifestParseError {
                module: path.to_string_lossy().into(),
                message: format!("failed to read manifest file: {e}"),
            })?;
        let manifest = Self::from_json(&content)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Serialize this manifest to a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, KernelError> {
        serde_json::to_string_pretty(self)
            .map_err(|e| KernelError::Internal(format!("failed to serialize manifest: {e}")))
    }

    /// Validate that all required fields are present and well-formed,
    /// following the rules in `docs/specs/module-manifest.schema.json`.
    ///
    /// Returns `Ok(())` if the manifest is valid, or a descriptive error.
    pub fn validate(&self) -> Result<(), KernelError> {
        // ── id must be non-empty and kebab-case ───────────────────
        if self.id.is_empty() {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest id must not be empty".into(),
            });
        }
        if self.id.chars().count() > 64 {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest id must be at most 64 characters".into(),
            });
        }
        if !self.id.as_bytes()[0].is_ascii_lowercase()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: format!(
                    "manifest id must be kebab-case (lowercase, digits, hyphens only), got '{id}'",
                    id = self.id
                ),
            });
        }

        // ── name must be non-empty ────────────────────────────────
        if self.name.is_empty() {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest name must not be empty".into(),
            });
        }

        if self.name.chars().count() > 128 {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest name must be at most 128 characters".into(),
            });
        }
        if self.description.chars().count() > 512 {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest description must be at most 512 characters".into(),
            });
        }
        if self.author.chars().count() > 128 {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest author must be at most 128 characters".into(),
            });
        }

        // ── version must be non-empty and valid SemVer ─────────────
        if self.version.is_empty() {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: "manifest version must not be empty".into(),
            });
        }
        let parts: Vec<&str> = self.version.split('.').collect();
        if parts.len() != 3
            || parts.iter().any(|p| {
                p.is_empty()
                    || !p.bytes().all(|b| b.is_ascii_digit())
                    || (p.len() > 1 && p.starts_with('0'))
            })
        {
            return Err(KernelError::ManifestParseError {
                module: self.id.clone(),
                message: format!(
                    "invalid version '{}': expected semver format (X.Y.Z)",
                    self.version
                ),
            });
        }

        // ── dependencies must be unique ───────────────────────────
        {
            let mut seen = std::collections::HashSet::new();
            for dep in &self.dependencies {
                if !seen.insert(dep) {
                    return Err(KernelError::ManifestParseError {
                        module: self.id.clone(),
                        message: format!("duplicate dependency '{dep}' in manifest"),
                    });
                }
                if !is_kebab_id(dep) {
                    return Err(KernelError::ManifestParseError {
                        module: self.id.clone(),
                        message: format!(
                            "invalid dependency '{dep}': must be a kebab-case module id"
                        ),
                    });
                }
            }
        }

        // ── permissions must be unique and follow domain:action ────
        {
            let mut seen = std::collections::HashSet::new();
            for perm in &self.permissions {
                if !seen.insert(perm) {
                    return Err(KernelError::ManifestParseError {
                        module: self.id.clone(),
                        message: format!("duplicate permission '{perm}' in manifest"),
                    });
                }
                // Schema pattern ^[a-z][a-z0-9-]*:[a-z][a-z0-9-]*$ — one
                // colon, kebab-case domain and action.
                let valid = perm
                    .split_once(':')
                    .is_some_and(|(domain, action)| is_kebab_id(domain) && is_kebab_id(action));
                if !valid {
                    return Err(KernelError::ManifestParseError {
                        module: self.id.clone(),
                        message: format!(
                            "invalid permission '{perm}': expected <domain>:<action> format"
                        ),
                    });
                }
            }
        }

        // ── capabilities must be unique and well-formed ───────────
        {
            let mut seen = std::collections::HashSet::new();
            for cap in &self.capabilities {
                if !seen.insert(cap) {
                    return Err(KernelError::ManifestParseError {
                        module: self.id.clone(),
                        message: format!("duplicate capability '{cap}' in manifest"),
                    });
                }
                // Schema pattern ^[a-z][a-z0-9-]*:[a-z][a-z0-9_-]*$ —
                // stricter than Capability::parse, which accepts any
                // non-empty halves for the open runtime vocabulary.
                let valid = cap.split_once(':').is_some_and(|(ns, action)| {
                    is_kebab_id(ns)
                        && action
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_lowercase())
                        && action.chars().all(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'
                        })
                });
                if !valid {
                    return Err(KernelError::ManifestParseError {
                        module: self.id.clone(),
                        message: format!(
                            "invalid capability '{cap}': expected <namespace>:<action> format"
                        ),
                    });
                }
            }
        }

        // ── database_namespace, when declared, is a table prefix ──
        // Schema pattern ^[a-z][a-z0-9_]*_$ (max 64); empty = undeclared.
        if !self.database_namespace.is_empty() {
            let ns = &self.database_namespace;
            let valid = ns.chars().count() <= 64
                && ns.ends_with('_')
                && ns.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && ns
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !valid {
                return Err(KernelError::ManifestParseError {
                    module: self.id.clone(),
                    message: format!(
                        "invalid database_namespace '{ns}': must match ^[a-z][a-z0-9_]*_$"
                    ),
                });
            }
        }

        Ok(())
    }
}

/// Schema id shape `^[a-z][a-z0-9-]*$`, shared by the module id,
/// dependency ids, and the domain/action halves of a permission.
fn is_kebab_id(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
