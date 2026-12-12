//! Build-time checks of routes: target names several spokes answer to.
//!
//! A spoke joins a route with `[meta.route]` ([`RouteMeta`]): `name` is the
//! target callers may ask for in place of a spoke, and `when` names the root
//! hub values that pick this member when a document is written. The member
//! without `when` is the route's default. So that every write has exactly one
//! answer, whatever order the spokes are listed in:
//!
//! - `E122` — a route without exactly one default; a member `when` that is
//!   empty, or whose entry is no text test of a root hub key (the checks of
//!   alternatives, [`crate::alt::when_entry_problem`]); two members whose
//!   `when`s can hold together (they must test one key with conditions that
//!   exclude each other); or a name that is no identifier or that a format
//!   name already answers to.

use std::collections::BTreeMap;

use crate::error::{Diagnostic, Severity};
use crate::hub::{CanonicalModel, CanonicalScope};
use crate::ir::MappingIr;
use crate::meta::RouteMeta;

/// The routes the emitted spokes `irs` declare: name → members (spoke id and
/// its `[meta.route]`), in spoke id order.
pub fn routes(irs: &BTreeMap<String, MappingIr>) -> BTreeMap<&str, Vec<(&str, &RouteMeta)>> {
    let mut routes: BTreeMap<&str, Vec<(&str, &RouteMeta)>> = BTreeMap::new();
    for (spoke, ir) in irs {
        if let Some(route) = &ir.meta.route {
            routes
                .entry(route.name.as_str())
                .or_default()
                .push((spoke, route));
        }
    }
    routes
}

/// Checks every route the emitted spokes `irs` declare against each other,
/// the spokes' format names and the root keys of `hub` (`E122`).
pub fn check_routes(irs: &BTreeMap<String, MappingIr>, hub: &CanonicalModel) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let formats: Vec<String> = irs
        .values()
        .map(|ir| {
            let meta = &ir.meta;
            meta.source_model
                .clone()
                .unwrap_or_else(|| format!("{}:{}", meta.doc_format, meta.format_version))
        })
        .collect();
    for (name, members) in routes(irs) {
        let first = members[0].0;
        if crate::slug_of(name).is_err() {
            diags.push(error(
                first,
                format!("route name `{name}` is no identifier"),
            ));
        }
        // A format name answers to itself and to its bare prefix.
        if let Some(format) = formats.iter().find(|f| {
            f.eq_ignore_ascii_case(name)
                || f.split_once(':')
                    .is_some_and(|(bare, _)| bare.eq_ignore_ascii_case(name))
        }) {
            diags.push(error(
                first,
                format!("route name `{name}` is already the name of the format `{format}`"),
            ));
        }
        let defaults: Vec<&str> = members
            .iter()
            .filter(|(_, r)| r.when.is_none())
            .map(|(spoke, _)| *spoke)
            .collect();
        if defaults.len() != 1 {
            diags.push(error(
                first,
                format!(
                    "route `{name}` needs exactly one member without `when` (its default), \
                     has {defaults:?}"
                ),
            ));
        }
        for (i, (spoke, route)) in members.iter().enumerate() {
            let Some(when) = &route.when else {
                continue;
            };
            if when.is_empty() {
                diags.push(error(
                    spoke,
                    "an empty route `when` always holds; leave it out for the default".to_string(),
                ));
            }
            for (key, cond) in when {
                let scope = CanonicalScope::Root;
                if let Some(problem) = crate::alt::when_entry_problem(hub, &scope, key, cond) {
                    diags.push(error(
                        spoke,
                        format!("route `when` entry `{key}`: {problem}"),
                    ));
                }
            }
            for (other, other_route) in &members[i + 1..] {
                let Some(other_when) = &other_route.when else {
                    continue;
                };
                let exclusive = when
                    .iter()
                    .any(|(key, c)| other_when.get(key).is_some_and(|o| c.excludes(o)));
                if !exclusive {
                    diags.push(error(
                        spoke,
                        format!(
                            "its route `when` and `{other}`'s can both hold: test one key \
                             with values that exclude each other"
                        ),
                    ));
                }
            }
        }
    }
    diags
}

fn error(spoke: &str, message: String) -> Diagnostic {
    Diagnostic {
        code: "E122".to_string(),
        severity: Severity::Error,
        source_node: Some(spoke.to_string()),
        message,
        span: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::derive_hub;
    use crate::ir::build_ir;
    use crate::parse::parse_mapping;

    fn ir(doc_format: &str, route: &str) -> MappingIr {
        let src = format!(
            r#"
            [meta]
            doc_format = "{doc_format}"
            format_version = "1"
            mapping_version = "1"
            canonical_model = "c:1"
            root = "Invoice"
            {route}

            [Invoice.TypeCode]
            type = "string"
            canonical_key = "TypeCode"

            [Invoice.Total]
            type = "decimal"
            canonical_key = "Total"
            "#
        );
        build_ir(&[parse_mapping(&src).expect("parses")]).0
    }

    fn messages(spokes: &[(&str, &str)]) -> Vec<String> {
        let irs: BTreeMap<String, MappingIr> = spokes
            .iter()
            .map(|(id, route)| (id.to_string(), ir(id, route)))
            .collect();
        let (hub, _) = derive_hub(irs.values());
        check_routes(&irs, &hub)
            .into_iter()
            .map(|d| {
                assert_eq!(d.code, "E122");
                d.message
            })
            .collect()
    }

    const DEFAULT: &str = "[meta.route]\nname = \"doc\"";
    const CREDIT: &str = "[meta.route]\nname = \"doc\"\nwhen = { TypeCode = [\"381\", \"396\"] }";

    #[test]
    fn test_a_default_and_a_member_with_when_are_clean() {
        assert!(messages(&[("invoice", DEFAULT), ("credit", CREDIT), ("other", "")]).is_empty());
    }

    #[test]
    fn test_a_route_needs_exactly_one_default() {
        let none = messages(&[("credit", CREDIT)]);
        assert!(
            none[0].contains("exactly one member without `when`"),
            "{none:?}"
        );
        let two = messages(&[("a", DEFAULT), ("b", DEFAULT)]);
        assert!(two[0].contains(r#"["a", "b"]"#), "{two:?}");
    }

    #[test]
    fn test_members_whose_when_can_both_hold_are_refused() {
        let debit = "[meta.route]\nname = \"doc\"\nwhen = { TypeCode = [\"383\", \"396\"] }";
        let out = messages(&[("invoice", DEFAULT), ("credit", CREDIT), ("debit", debit)]);
        assert!(out[0].contains("can both hold"), "{out:?}");
    }

    #[test]
    fn test_when_entries_must_test_text_root_keys() {
        let bad =
            "[meta.route]\nname = \"doc\"\nwhen = { Total = \"1\", Nope = { present = true } }";
        let out = messages(&[("invoice", DEFAULT), ("credit", bad)]);
        assert_eq!(out.len(), 2, "{out:?}");
        let empty = "[meta.route]\nname = \"doc\"\nwhen = {}";
        let out = messages(&[("invoice", DEFAULT), ("credit", empty)]);
        assert!(out[0].contains("always holds"), "{out:?}");
    }

    #[test]
    fn test_a_route_name_must_not_be_a_format_name() {
        let out = messages(&[("invoice", "[meta.route]\nname = \"INVOICE\"")]);
        assert!(out[0].contains("format `invoice:1`"), "{out:?}");
        let out = messages(&[("invoice", "[meta.route]\nname = \"--\"")]);
        assert!(out[0].contains("no identifier"), "{out:?}");
    }
}
