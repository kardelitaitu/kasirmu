/*
last audited 25-07-26 by RSA-Agent (kasirmu-cli slice B: verified)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: clean — clap definitions / error taxonomy / deny(unsafe_code) crate root
next: none | perf: N/A
*/
//! Error type for the `kasir` binary, and the exit-code contract it drives.
//!
//! Exit codes (stable; `docs/plans/_active/plan-cli-production-readiness.md`):
//! 0 success, 1 runtime, 2 usage (clap), 3 not found, 4 validation,
//! 5 conflict. Handlers keep returning `anyhow::Result`; [`CliError::classify`]
//! recovers a typed [`CliError`] or a [`kasirmu_core::CoreError`] from the
//! anyhow chain once, at the process boundary.

use std::fmt;

use anyhow::Error as AnyhowError;
use kasirmu_core::CoreError;

/// Errors that can originate in the `kasir` command-line tool.
#[derive(Debug)]
#[non_exhaustive]
pub enum CliError {
    /// A lookup by id returned no row (exit 3).
    NotFound {
        /// The kind of entity that was looked up (e.g. `product`).
        entity: &'static str,
        /// The id or SKU that was looked up.
        id: String,
    },

    /// A value failed validation (exit 4).
    Validation {
        /// The field that failed validation.
        field: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },

    /// The request conflicts with existing state (exit 5).
    Conflict {
        /// Human-readable description of the conflict.
        message: String,
    },

    /// A clap usage error, rendered before dispatch (exit 2).
    ///
    /// `run` parses with `try_parse_from` so a machine consumer that asked for
    /// JSON gets one `{"error": …}` document for a bad flag or subcommand
    /// instead of clap's human-readable block. Text mode prints the rendered
    /// clap message verbatim, so the bytes operators see are unchanged.
    Usage(String),

    /// A runtime failure — I/O, SQLite, crypto, lock (exit 1).
    Runtime(AnyhowError),

    /// A verification command found problems (exit 1).
    ///
    /// The command has already printed the findings in its own format (a JSON
    /// array on stdout, or the text report), so [`Self::report`] is silent for
    /// this variant: an operator must not see a second, differently-shaped
    /// "error" after the finding document.
    Finding(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { entity, id } => {
                write!(f, "{} not found: {id}", capitalize(entity))
            }
            Self::Validation { message, .. } => write!(f, "Validation error: {message}"),
            Self::Conflict { message } => write!(f, "Conflict: {message}"),
            Self::Runtime(error) => write!(f, "{error}"),
            Self::Finding(message) => write!(f, "{message}"),
            Self::Usage(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Runtime(error) => Some(error.as_ref()),
            Self::NotFound { .. }
            | Self::Validation { .. }
            | Self::Conflict { .. }
            | Self::Usage(_)
            | Self::Finding(_) => None,
        }
    }
}

impl From<AnyhowError> for CliError {
    fn from(error: AnyhowError) -> Self {
        Self::Runtime(error)
    }
}

/// Capitalize the first character of an entity name for the human message.
fn capitalize(entity: &str) -> String {
    let mut chars = entity.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::default(),
    }
}

impl CliError {
    /// A not-found error with the entity named for the operator.
    pub fn not_found(entity: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity,
            id: id.into(),
        }
    }

    /// The stable machine-readable kind used by `--format json` errors.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "not_found",
            Self::Usage(_) => "usage",
            Self::Validation { .. } => "validation",
            Self::Conflict { .. } => "conflict",
            Self::Runtime(_) | Self::Finding(_) => "runtime",
        }
    }

    /// The process exit code this error maps to.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::NotFound { .. } => 3,
            Self::Usage(_) => 2,
            Self::Validation { .. } => 4,
            Self::Conflict { .. } => 5,
            Self::Runtime(_) | Self::Finding(_) => 1,
        }
    }

    /// Write the error to stderr in the active output format.
    ///
    /// Text mode keeps the one-line `Error: …` shape. JSON mode writes one
    /// `{"error": {...}}` object with the stable fields `kind`, `code` and
    /// `message`, plus `entity`/`id` or `field` when the variant carries them.
    /// stdout is left empty: an error is not a data document.
    pub fn report(&self) {
        if let Some(text) = self.report_text(crate::output::is_json()) {
            eprintln!("{text}");
        }
    }

    /// The line [`Self::report`] writes to stderr, or `None` when the
    /// variant stays silent. Split out so the silence is pinnable: a
    /// negated Finding check (findings double-reported, every other
    /// error swallowed) survived because stderr is not captured here.
    fn report_text(&self, json: bool) -> Option<String> {
        if matches!(self, Self::Finding(_)) {
            return None;
        }
        if !json {
            return Some(match self {
                Self::Usage(message) => message.clone(),
                _ => format!("Error: {self}"),
            });
        }
        let mut error = serde_json::Map::new();
        error.insert("kind".to_string(), serde_json::json!(self.kind()));
        error.insert("code".to_string(), serde_json::json!(self.exit_code()));
        error.insert("message".to_string(), serde_json::json!(self.to_string()));
        match self {
            Self::NotFound { entity, id } => {
                error.insert("entity".to_string(), serde_json::json!(entity));
                error.insert("id".to_string(), serde_json::json!(id));
            }
            Self::Validation { field, .. } => {
                error.insert("field".to_string(), serde_json::json!(field));
            }
            Self::Conflict { .. } | Self::Runtime(_) | Self::Finding(_) => {}
            Self::Usage(_) => {}
        }
        let document = serde_json::json!({ "error": error });
        serde_json::to_string(&document).ok()
    }

    /// Classify an anyhow error raised by a handler.
    ///
    /// A [`CliError`] returned directly by a handler survives `anyhow` as the
    /// top-level error and is recovered here. Otherwise the chain is searched
    /// for a [`CoreError`], whose not-found/validation/conflict variants carry
    /// the exit-code meaning; everything else is a runtime failure.
    pub fn classify(error: AnyhowError) -> Self {
        let error = match error.downcast::<Self>() {
            Ok(cli) => return cli,
            Err(error) => error,
        };
        if let Some(core) = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<CoreError>())
        {
            return Self::from_core(core);
        }
        Self::Runtime(error)
    }

    /// Map a core error's actionable variants; the rest stay runtime failures.
    pub fn from_core(error: &CoreError) -> Self {
        match error {
            CoreError::NotFound { entity, id } => Self::NotFound {
                entity,
                id: id.clone(),
            },
            CoreError::Validation { field, message } => Self::Validation {
                field,
                message: message.clone(),
            },
            CoreError::Conflict { entity, field } => Self::Conflict {
                message: format!("{entity} already exists ({field})"),
            },
            other => Self::Runtime(anyhow::anyhow!("{other}")),
        }
    }
}

/// Tests live beside the production file (repo convention).
#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
