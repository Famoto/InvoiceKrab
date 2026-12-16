//! Human-readable text output: usage, the version, the format list, and
//! diagnostics.
//!
//! These build the strings [`run`](super::run) prints; keeping them pure makes
//! the wording testable without capturing process streams.

use crate::{Route, Spoke};
use einvoice_transformator::result::{MappingDiagnostic, Severity};

/// One-line usage summary, with the formats this build knows about.
pub fn usage() -> String {
    format!(
        "krab-cli — transform an e-invoice XML document between formats\n\
         \n\
         USAGE:\n    \
         krab-cli <INPUT> <TARGET-FORMAT> [--from <SOURCE-FORMAT>] [--out <FILE>]\n    \
         krab-cli --analyze [SOURCE-FORMAT [TARGET-FORMAT]] [--deny-lossy]\n    \
         krab-cli --keys [FORMAT]\n    \
         krab-cli --check [ROOT]\n    \
         krab-cli --list\n    \
         krab-cli --version\n    \
         krab-cli --help\n\
         \n\
         ARGS:\n    \
         <INPUT>            Source XML file, or `-` to read stdin\n    \
         <TARGET-FORMAT>    Format to emit (see --list)\n\
         \n\
         OPTIONS:\n    \
         --from <FORMAT>    Source format; auto-detected when omitted\n    \
         --out <FILE>       Write to FILE instead of stdout\n    \
         --analyze          Report transforms' loss/error state: the whole matrix,\n                       \
         one source's row, or one SOURCE TARGET pair in full\n    \
         --to <FORMAT>      With --analyze: the target format of the pair\n    \
         --deny-lossy       With --analyze: exit 65 unless every reported\n                       \
         transform is lossless (a CI gate)\n    \
         --keys [FORMAT]    Show canonical main keys (a mapping-authoring aid);\n                       \
         with FORMAT, that spoke's covered vs. unused keys\n    \
         --check [ROOT]     Run the schema-conformance checks the mappings declare\n                       \
         (sample and output XSD validity, round trips) on the\n                       \
         files under ROOT (default: .); exit 65 on a failure\n    \
         --list             List available formats\n    \
         -V, --version      Show the engine version and the compiled mappings\n    \
         -h, --help         Show this help\n\
         \n\
         FORMATS:\n{}",
        format_list()
    )
}

/// A newline-separated, indented list of available format names: the
/// spokes, then the routes with their members.
pub fn format_list() -> String {
    let routes = Route::ALL.iter().map(|r| {
        let members: Vec<&str> = r.members().iter().map(|s| s.name()).collect();
        format!("    {} (route: {})", r.name(), members.join(", "))
    });
    Spoke::ALL
        .iter()
        .map(|s| format!("    {}", s.name()))
        .chain(routes)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The `--version` text of `program`: the engine version, then every
/// compiled mapping with its own `mapping_version`, since what a build
/// converts depends on the mappings compiled into it as much as on the engine.
pub fn version_text(program: &str) -> String {
    let mut out = format!("{program} {}\nmappings:\n", env!("CARGO_PKG_VERSION"));
    for spoke in Spoke::ALL {
        out.push_str(&format!(
            "    {} (mapping {})\n",
            spoke.name(),
            spoke.mapping_version()
        ));
    }
    out
}

/// Renders mapping diagnostics into a human-readable, newline-terminated block:
/// one line per diagnostic, ending in its collection item (counted from 1)
/// or, for a summary entry that stands for several, the count and the first
/// items.
///
/// Returns an empty string when there are no diagnostics.
pub fn render_diagnostics(diagnostics: &[MappingDiagnostic]) -> String {
    let mut out = String::new();
    for d in diagnostics {
        let level = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        };
        let items: Vec<String> = d.items.iter().map(|i| (i + 1).to_string()).collect();
        let more = if d.count > d.items.len() { ", …" } else { "" };
        let place = match (d.count, items.as_slice()) {
            (1, []) => String::new(),
            (1, [item]) => format!(" (item {item})"),
            (count, []) => format!(" ({count} times)"),
            (count, items) => format!(" ({count} items: {}{more})", items.join(", ")),
        };
        out.push_str(&format!(
            "{level} [{}] {}: {}{place}\n",
            d.code, d.source_node, d.message
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn test_render_diagnostics_empty_is_empty() {
        assert_eq!(render_diagnostics(&[]), "");
    }

    #[test]
    fn test_render_diagnostics_formats_each_line() {
        let diags = vec![
            MappingDiagnostic::new(
                Severity::Warning,
                "FALLBACK_USED",
                "Invoice.ID",
                "took fallback",
            ),
            MappingDiagnostic::new(
                Severity::Error,
                "REQUIRED_MISSING",
                "Invoice.ID",
                "is required",
            ),
        ];
        let out = render_diagnostics(&diags);
        assert_eq!(
            out,
            "warning [FALLBACK_USED] Invoice.ID: took fallback\n\
             error [REQUIRED_MISSING] Invoice.ID: is required\n"
        );
    }

    #[test]
    fn test_render_diagnostics_names_items_and_counts() {
        let mut one = MappingDiagnostic::new(Severity::Error, "R", "Line.ID", "missing");
        one.items = vec![4];
        let mut many = one.clone();
        many.count = 20000;
        many.items = vec![0, 1, 2];
        let mut unplaced = MappingDiagnostic::new(Severity::Warning, "W", "n", "w");
        unplaced.count = 2;
        assert_eq!(
            render_diagnostics(&[one, many, unplaced]),
            "error [R] Line.ID: missing (item 5)\n\
             error [R] Line.ID: missing (20000 items: 1, 2, 3, …)\n\
             warning [W] n: w (2 times)\n"
        );
    }

    #[test]
    fn test_format_list_contains_every_spoke() {
        let list = format_list();
        for spoke in Spoke::ALL {
            assert!(list.contains(spoke.name()), "missing {}", spoke.name());
        }
    }
}
