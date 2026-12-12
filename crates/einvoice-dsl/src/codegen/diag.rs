//! Emission of diagnostic pushes into generated code.

use std::fmt::Write as _;

/// A diagnostic-construction snippet to emit into generated code.
///
/// Build with [`DiagSpec::new`] (the four always-present fields), chain the
/// optional provenance setters, then call [`DiagSpec::emit`] to render the
/// `diagnostics.push(DiagSite { .. }, index, message)`. `msg` is a Rust
/// expression — a string literal, which goes into the site, or a `format!`
/// call quoting a document value, which is passed per occurrence.
pub(super) struct DiagSpec<'a> {
    severity: &'a str,
    code: &'a str,
    node_id: &'a str,
    msg: &'a str,
    canonical_key: Option<&'a str>,
    source_path: Option<&'a str>,
    index_var: Option<&'a str>,
    fallback_chain: Option<&'a str>,
}

impl<'a> DiagSpec<'a> {
    /// A diagnostic with the four required fields and no provenance.
    pub(super) fn new(severity: &'a str, code: &'a str, node_id: &'a str, msg: &'a str) -> Self {
        Self {
            severity,
            code,
            node_id,
            msg,
            canonical_key: None,
            source_path: None,
            index_var: None,
            fallback_chain: None,
        }
    }

    /// Sets the canonical key the diagnostic is about.
    pub(super) fn key(mut self, key: &'a str) -> Self {
        self.canonical_key = Some(key);
        self
    }

    /// Sets the source path the diagnostic is about.
    pub(super) fn path(mut self, path: &'a str) -> Self {
        self.source_path = Some(path);
        self
    }

    /// Sets the collection-index variable (a no-op when `None`).
    pub(super) fn index(mut self, index_var: Option<&'a str>) -> Self {
        self.index_var = index_var;
        self
    }

    /// Sets the fallback-chain `&[...]` expression.
    pub(super) fn chain(mut self, chain: &'a str) -> Self {
        self.fallback_chain = Some(chain);
        self
    }

    /// Renders the push of the diagnostic's site, indented by `pad`.
    pub(super) fn emit(&self, out: &mut String, pad: &str) {
        let Self {
            severity,
            code,
            node_id,
            msg,
            ..
        } = self;
        let quoted = |v: Option<&str>| v.map_or("None".to_string(), |v| format!("Some({v:?})"));
        let (message, dynamic) = if msg.starts_with('"') {
            (*msg, "None".to_string())
        } else {
            ("\"\"", format!("Some({msg})"))
        };
        let _ = writeln!(
            out,
            "{pad}diagnostics.push(DiagSite {{ severity: {severity}, code: {code:?}, node: {node_id:?}, key: {}, path: {}, chain: {}, message: {message} }}, {}, {dynamic});",
            quoted(self.canonical_key),
            quoted(self.source_path),
            self.fallback_chain.unwrap_or("&[]"),
            self.index_var
                .map_or("None".to_string(), |idx| format!("Some({idx})")),
        );
    }
}
