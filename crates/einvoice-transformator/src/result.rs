//! Mapping results and runtime diagnostics.
//!
//! This module owns the structured output of a generated mapper run: a
//! [`MappingResult`] carrying an optional produced value plus a list of
//! [`MappingDiagnostic`]s.
//!
//! # Structure
//!
//! - [`Severity`] — the diagnostic level (error / warning / info).
//! - [`MappingDiagnostic`] — a single runtime diagnostic with provenance
//!   (source node, canonical key, source path, fallback chain, ...).
//! - [`MappingResult`] — the value produced by a mapper plus its diagnostics.
//! - [`DiagSite`] — the place that reports a diagnostic: everything but the
//!   occurrence's item and value, written as literals in generated code.
//! - [`Diagnostics`] — the collector a mapper run pushes into, in a
//!   [`Detail`] mode.
//!
//! # Behavior
//!
//! Generated code pushes a [`DiagSite`] per occurrence, with the collection
//! item and, for a message that quotes a document value, the message. In
//! [`Detail::Summary`] the collector keeps one entry per site with a count and
//! the first [`SAMPLES`] items, so its memory is bounded by the mapping, not by
//! the document (#89). [`Detail::Full`] keeps every occurrence.
//! [`MappingResult::has_errors`] reports whether any diagnostic is an error.
//!
//! # Testing
//!
//! Unit tests cover construction defaults, the `has_errors` predicate across
//! severities, and both collector modes.

use std::collections::HashMap;

use serde::Serialize;

/// The level of a [`MappingDiagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// A hard failure: the mapping could not satisfy a requirement.
    Error,
    /// A non-fatal issue worth surfacing.
    Warning,
    /// Informational provenance (e.g. a fallback was taken).
    Info,
}

/// A runtime diagnostic emitted by a generated mapper.
///
/// Construct with [`MappingDiagnostic::new`] and set the optional provenance
/// fields directly as needed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MappingDiagnostic {
    /// Diagnostic severity.
    pub severity: Severity,
    /// Stable machine code, e.g. `"FALLBACK_USED"`, `"REQUIRED_MISSING"`.
    pub code: String,
    /// The node id that produced this diagnostic.
    pub source_node: String,
    /// The canonical hub key involved, if any.
    pub canonical_key: Option<String>,
    /// The source document path involved, if any.
    pub source_path: Option<String>,
    /// The collection index involved, if this is within a collection.
    pub collection_index: Option<usize>,
    /// Node ids tried, in order, when resolving a fallback chain.
    pub fallback_chain: Vec<String>,
    /// Human-readable message (of the first occurrence, in a summary).
    pub message: String,
    /// How many occurrences this entry stands for: always 1 in
    /// [`Detail::Full`].
    pub count: usize,
    /// The collection indices of the first [`SAMPLES`] occurrences that have
    /// one.
    pub items: Vec<usize>,
}

impl MappingDiagnostic {
    /// Creates a diagnostic with the required fields set; all optional
    /// provenance fields default to `None` / empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use einvoice_transformator::result::{MappingDiagnostic, Severity};
    ///
    /// let d = MappingDiagnostic::new(Severity::Error, "REQUIRED_MISSING", "n1", "missing");
    /// assert_eq!(d.severity, Severity::Error);
    /// assert!(d.canonical_key.is_none());
    /// assert!(d.fallback_chain.is_empty());
    /// ```
    pub fn new(
        severity: Severity,
        code: &str,
        source_node: &str,
        message: impl Into<String>,
    ) -> Self {
        MappingDiagnostic {
            severity,
            code: code.to_string(),
            source_node: source_node.to_string(),
            canonical_key: None,
            source_path: None,
            collection_index: None,
            fallback_chain: Vec::new(),
            message: message.into(),
            count: 1,
            items: Vec::new(),
        }
    }
}

/// How many collection indices a summary entry keeps.
pub const SAMPLES: usize = 3;

/// The place that reports a diagnostic: all of it but the occurrence's
/// collection index and quoted value is fixed when the mapping is compiled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DiagSite {
    /// Diagnostic severity.
    pub severity: Severity,
    /// Stable machine code.
    pub code: &'static str,
    /// The node id that reports.
    pub node: &'static str,
    /// The canonical hub key involved, if any.
    pub key: Option<&'static str>,
    /// The source document path involved, if any.
    pub path: Option<&'static str>,
    /// Node ids tried, in order, when resolving a fallback chain.
    pub chain: &'static [&'static str],
    /// The message, unless the occurrence brings its own.
    pub message: &'static str,
}

/// How much a [`Diagnostics`] collector keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detail {
    /// One entry per [`DiagSite`], with a count and the first [`SAMPLES`]
    /// collection indices: memory bounded by the mapping, whatever the
    /// document holds.
    #[default]
    Summary,
    /// Every occurrence, in emission order.
    Full,
}

/// The diagnostics of one mapper run, collapsed per site on insert in
/// [`Detail::Summary`].
#[derive(Debug, Default)]
pub struct Diagnostics {
    detail: Detail,
    entries: Vec<MappingDiagnostic>,
    seen: HashMap<DiagSite, usize>,
}

impl Diagnostics {
    /// An empty collector in `detail` mode.
    pub fn new(detail: Detail) -> Self {
        Diagnostics {
            detail,
            ..Diagnostics::default()
        }
    }

    /// Records one occurrence of `site`, at collection `index` if any, with
    /// `message` in place of the site's own when the occurrence quotes a value.
    pub fn push(&mut self, site: DiagSite, index: Option<usize>, message: Option<String>) {
        if self.detail == Detail::Summary {
            if let Some(&at) = self.seen.get(&site) {
                let entry = &mut self.entries[at];
                entry.count += 1;
                if let Some(index) = index
                    && entry.items.len() < SAMPLES
                {
                    entry.items.push(index);
                }
                return;
            }
            self.seen.insert(site, self.entries.len());
        }
        let mut d = MappingDiagnostic::new(
            site.severity,
            site.code,
            site.node,
            message.unwrap_or_else(|| site.message.to_string()),
        );
        d.canonical_key = site.key.map(str::to_string);
        d.source_path = site.path.map(str::to_string);
        d.collection_index = index;
        d.fallback_chain = site.chain.iter().map(|n| n.to_string()).collect();
        d.items.extend(index);
        self.entries.push(d);
    }

    /// The collected diagnostics, in first-occurrence order.
    pub fn finish(self) -> Vec<MappingDiagnostic> {
        self.entries
    }
}

/// The result of running a generated mapper.
#[derive(Debug, Clone, PartialEq)]
pub struct MappingResult<T> {
    /// The produced value, if the mapping succeeded in building one.
    pub value: Option<T>,
    /// All diagnostics emitted during the run, in emission order.
    pub diagnostics: Vec<MappingDiagnostic>,
}

impl<T> MappingResult<T> {
    /// Creates a result from a value and its diagnostics.
    pub fn new(value: Option<T>, diagnostics: Vec<MappingDiagnostic>) -> Self {
        MappingResult { value, diagnostics }
    }

    /// Returns `true` if any diagnostic has [`Severity::Error`].
    ///
    /// # Examples
    ///
    /// ```
    /// use einvoice_transformator::result::{MappingDiagnostic, MappingResult, Severity};
    ///
    /// let ok: MappingResult<()> = MappingResult::new(Some(()), vec![]);
    /// assert!(!ok.has_errors());
    ///
    /// let bad: MappingResult<()> = MappingResult::new(
    ///     None,
    ///     vec![MappingDiagnostic::new(Severity::Error, "X", "n", "boom")],
    /// );
    /// assert!(bad.has_errors());
    /// ```
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_diagnostic_defaults_optional_fields() {
        let d = MappingDiagnostic::new(
            Severity::Warning,
            "FALLBACK_USED",
            "node-7",
            "used fallback",
        );
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.code, "FALLBACK_USED");
        assert_eq!(d.source_node, "node-7");
        assert_eq!(d.message, "used fallback");
        assert_eq!(d.canonical_key, None);
        assert_eq!(d.source_path, None);
        assert_eq!(d.collection_index, None);
        assert!(d.fallback_chain.is_empty());
    }

    #[test]
    fn test_has_errors_with_no_diagnostics_is_false() {
        let r: MappingResult<i32> = MappingResult::new(Some(1), vec![]);
        assert!(!r.has_errors());
    }

    #[test]
    fn test_has_errors_with_only_warning_and_info_is_false() {
        let r: MappingResult<i32> = MappingResult::new(
            Some(1),
            vec![
                MappingDiagnostic::new(Severity::Warning, "W", "n", "w"),
                MappingDiagnostic::new(Severity::Info, "I", "n", "i"),
            ],
        );
        assert!(!r.has_errors());
    }

    #[test]
    fn test_has_errors_with_error_is_true() {
        let r: MappingResult<i32> = MappingResult::new(
            None,
            vec![
                MappingDiagnostic::new(Severity::Info, "I", "n", "i"),
                MappingDiagnostic::new(Severity::Error, "E", "n", "e"),
            ],
        );
        assert!(r.has_errors());
    }

    const SITE: DiagSite = DiagSite {
        severity: Severity::Error,
        code: "REQUIRED_MISSING",
        node: "Line.ID",
        key: Some("LineId"),
        path: Some("id"),
        chain: &[],
        message: "required value is missing",
    };

    fn push_lines(detail: Detail, lines: usize) -> Vec<MappingDiagnostic> {
        let mut diagnostics = Diagnostics::new(detail);
        for i in 0..lines {
            diagnostics.push(SITE, Some(i), None);
            diagnostics.push(
                DiagSite {
                    code: "TYPE_INVALID",
                    ..SITE
                },
                Some(i),
                Some(format!("`{i}` is not valid")),
            );
        }
        diagnostics.finish()
    }

    #[test]
    fn test_summary_keeps_one_entry_per_site_with_count_and_samples() {
        let d = push_lines(Detail::Summary, 1000);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].code.as_str(), d[0].count), ("REQUIRED_MISSING", 1000));
        assert_eq!(d[0].items, [0, 1, 2]);
        assert_eq!(d[0].canonical_key.as_deref(), Some("LineId"));
        assert_eq!(d[1].message, "`0` is not valid");
    }

    #[test]
    fn test_full_keeps_every_occurrence() {
        let d = push_lines(Detail::Full, 1000);
        assert_eq!(d.len(), 2000);
        assert!(d.iter().all(|d| d.count == 1));
        assert_eq!(d[1999].message, "`999` is not valid");
        assert_eq!(d[1999].collection_index, Some(999));
    }

    #[test]
    fn test_new_result_carries_value_and_diagnostics() {
        let diags = vec![MappingDiagnostic::new(Severity::Info, "I", "n", "i")];
        let r = MappingResult::new(Some("v".to_string()), diags.clone());
        assert_eq!(r.value, Some("v".to_string()));
        assert_eq!(r.diagnostics, diags);
    }
}
