//! Build-time codegen of the typed hub + native spoke mappers.
//!
//! Every `*.toml` in the `mappings/` directory of the configuration directory
//! is a spoke, and every `*.toml` in its `codecs/` a set of shared lexical
//! codecs. The configuration directory is `$KRAB_CONFIG_DIR` when set (an
//! absolute path: a user's own mappings, kept outside this repository), else
//! the workspace `config/` (the bundled demo mappings); see
//! [`config_dir`]. Nothing is
//! hardcoded here: the directories are scanned, and each spoke's identity — its
//! generated module name, its public `Spoke` enum variant, and its display name —
//! is derived from the file's reserved `[meta]` table, specifically
//! `meta.doc_format`. Adding a new format is therefore *only* a
//! matter of dropping a new TOML into `config/mappings/`.
//!
//! Every spoke is loaded and compiled through the *single* `einvoice-dsl`
//! pipeline — `einvoice_dsl::load_config` (codecs, then scan, parse, `inherits`
//! chains, disabled bases, slugs) then `einvoice_dsl::compile` — the same path
//! `cargo run -p einvoice-dsl -- check` uses. The build fails on any
//! error-severity diagnostic from *any* stage, including `validate` (e.g.
//! unknown codecs, bad source paths), so "fail at build time" is enforced by
//! the whole compiler, not a partial reimplementation of it. The result is
//! emitted, into `OUT_DIR`, as:
//!
//! - `hub.rs` — the typed `MainKey` hub (and `CompactHub`, its packed form the
//!   mappers run on), derived from the union of every spoke's
//!   canonical keys.
//! - `<slug>.rs` — one per spoke: its typed source structs, `from_xml`/`to_xml`,
//!   and the `read`/`write` mappers. Spokes generating identical struct text
//!   share one `shared_<n>.rs` structs module instead; a spoke whose whole
//!   module is byte-identical to an earlier one emits no file (aliased module).
//! - `spokes.rs` — the generated glue: a `mod <slug>` per spoke (include or
//!   alias), the shared structs modules, the public `Spoke` enum with each
//!   spoke's embedded transformation contract (`Spoke::contract`) and its
//!   schema-conformance declarations (`Spoke::schema`, `Spoke::samples`), and
//!   the `read`/`write` dispatch over it.
//!
//! `compile` synthesizes each spoke's typed source model from its nodes (the ids
//! mirror the XML element tree); `lib.rs` `include!`s the generated code. There is
//! no runtime interpretation and no hand-written model code: everything
//! downstream of the TOML is generated.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use einvoice_dsl::compile::{CompileOutput, SpokeInput};
use einvoice_dsl::ir::MappingIr;
use einvoice_dsl::{
    IdentityMeta, LoadedSpoke, SchemaMeta, Severity, SourceModelMeta, SpokeContract,
    SpokeDedupPlan, SpokeModule, check_derivations, compile, generate_hub_with, load_config,
    plan_spoke_dedup, render_contract, spoke_contract, when_expr,
};

/// One discovered spoke: its meta-derived names plus its compiled artifacts.
struct Spoke {
    /// `snake_case` module name and `<slug>.rs` file stem (e.g. `ubl_invoice`).
    slug: String,
    /// `PascalCase` public `Spoke` enum variant (e.g. `UblInvoice`).
    variant: String,
    /// Display id carried into `Spoke::name` (the source-model id from `[meta]`).
    name: String,
    /// The mapping's own version (`[meta].mapping_version`), carried into
    /// `Spoke::mapping_version`.
    mapping_version: String,
    /// The root XML element name (from `[meta].root`), carried into
    /// `Spoke::root` and `Spoke::identity`.
    root: String,
    /// The root element's namespace URI (`[meta.namespaces]` at `root_ns`),
    /// carried into `Spoke::identity`.
    namespace: Option<String>,
    /// The effective `[meta.identity]` (inherited by a CIUS), carried into
    /// `Spoke::identity`.
    identity: IdentityMeta,
    /// The compiled, normalized mapping IR.
    ir: MappingIr,
    /// The synthesized typed source model (input to codegen).
    source: SourceModelMeta,
    /// The spoke's transformation contract (embedded in the registry).
    contract: SpokeContract,
    /// The effective `[meta.schema]` (inherited by a CIUS), carried into
    /// `Spoke::schema`.
    schema: Option<SchemaMeta>,
    /// The workspace-relative sample documents this spoke reads, carried into
    /// `Spoke::samples`.
    samples: Vec<String>,
}

/// The build-time variable naming the configuration directory to compile.
const CONFIG_ENV: &str = "KRAB_CONFIG_DIR";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={CONFIG_ENV}");
    let config_dir = config_dir().unwrap_or_else(|e| panic!("{e}"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    // Re-run when codecs or spokes are added or removed, not only when one is
    // edited.
    for dir in ["mappings", "codecs", "derivations.toml"] {
        println!("cargo:rerun-if-changed={}", config_dir.join(dir).display());
    }

    // Load + compile every codec and spoke through the one shared DSL pipeline
    // — the same `load_config` + `compile` path `cargo run -p einvoice-dsl --
    // check` uses.
    let loaded = load_config(&config_dir)
        .unwrap_or_else(|e| panic!("loading {}: {e}", config_dir.display()));
    // The declared sample documents too: the loader checked they exist, and
    // a deleted one must fail the next build (E100).
    for path in loaded.files.iter().chain(&loaded.declared_files) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let inputs: Vec<SpokeInput> = loaded
        .spokes
        .iter()
        .map(|s| SpokeInput {
            id: s.slug.clone(),
            chain: &s.chain,
        })
        .collect();
    let mut out = compile(&inputs, &loaded.codecs);
    // The derivation rules are checked against the hub the spokes derived.
    out.diagnostics
        .extend(check_derivations(&out.hub, &loaded.derivations));
    assert_clean(&out);

    let spokes = collect_spokes(&out, &loaded.spokes);

    // Emit the shared hub once (already derived + validated by `compile`).
    std::fs::write(
        out_dir.join("hub.rs"),
        generate_hub_with(&out.hub, &loaded.derivations),
    )
    .expect("write hub.rs");

    // Plan the deduplicated spoke modules (shared structs modules for spokes
    // with identical synthesized source models, aliases for byte-identical
    // spokes — see `plan_spoke_dedup`), then write what the plan emitted.
    let triples: Vec<(&str, &MappingIr, &SourceModelMeta)> = spokes
        .iter()
        .map(|s| (s.slug.as_str(), &s.ir, &s.source))
        .collect();
    let plan = plan_spoke_dedup(&triples, &loaded.codecs, "super::hub");

    for (name, text) in &plan.shared_modules {
        let file = format!("{name}.rs");
        std::fs::write(out_dir.join(&file), text).unwrap_or_else(|e| panic!("write {file}: {e}"));
    }
    for (spoke, module) in spokes.iter().zip(&plan.modules) {
        let SpokeModule::Emit(code) = module else {
            continue; // aliased: no file of its own
        };
        let file = format!("{}.rs", spoke.slug);
        std::fs::write(out_dir.join(&file), code).unwrap_or_else(|e| panic!("write {file}: {e}"));
    }

    // Emit the dispatch glue (module decls + `Spoke` enum + read/write).
    std::fs::write(out_dir.join("spokes.rs"), generate_dispatch(&spokes, &plan))
        .expect("write spokes.rs");
}

/// The configuration directory to compile.
///
/// `$KRAB_CONFIG_DIR` wins when set and not empty. It must be absolute: a build script runs
/// in the crate's own directory, so a relative path would silently depend on
/// where the crate happens to sit (a git checkout, `cargo vendor`, the
/// registry cache). In `.cargo/config.toml`, `[env] KRAB_CONFIG_DIR = { value
/// = "config", relative = true }` makes a project-relative path absolute.
///
/// Unset, it is the workspace `config/` two levels above this crate, which
/// exists in a checkout of the repository. Anywhere else (a packaged crate)
/// there is no such directory and the build says how to point it at one.
fn config_dir() -> Result<PathBuf, String> {
    // Empty counts as unset, so a build argument left at its default (the
    // Dockerfile's `ARG KRAB_CONFIG_DIR=`) selects the bundled config.
    if let Some(value) = std::env::var_os(CONFIG_ENV).filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(&value);
        if !dir.is_absolute() {
            return Err(format!(
                "{CONFIG_ENV}={} must be an absolute path (in .cargo/config.toml use \
                 `[env] {CONFIG_ENV} = {{ value = \"...\", relative = true }}`)",
                dir.display()
            ));
        }
        if !dir.join("mappings").is_dir() {
            return Err(format!(
                "{CONFIG_ENV}={} has no `mappings/` directory",
                dir.display()
            ));
        }
        return Ok(dir);
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    manifest
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("config"))
        .filter(|dir| dir.join("mappings").is_dir())
        .ok_or_else(|| {
            format!(
                "no mapping configuration found: set {CONFIG_ENV} to the absolute path \
                 of a directory holding `mappings/` (and optionally `codecs/` and \
                 `derivations.toml`)"
            )
        })
}

/// Builds the per-spoke codegen descriptors from a clean [`CompileOutput`]. Every
/// name (`variant`, `name`, `root`) is derived from the compiled IR's `[meta]`,
/// and the `ir` + `source` are the exact artifacts `compile` validated; the
/// samples each spoke reads come from the loader (`loaded`).
fn collect_spokes(out: &CompileOutput, loaded: &[LoadedSpoke]) -> Vec<Spoke> {
    out.irs
        .iter()
        .map(|(slug, ir)| {
            let meta = &ir.meta;
            let name = meta
                .source_model
                .clone()
                .unwrap_or_else(|| format!("{}:{}", meta.doc_format, meta.format_version));
            let source = out
                .sources
                .get(slug)
                .unwrap_or_else(|| panic!("compile output missing source for `{slug}`"))
                .clone();
            let contract = spoke_contract(&name, ir, &source);
            let samples = loaded
                .iter()
                .find(|l| &l.slug == slug)
                .unwrap_or_else(|| panic!("loader output missing spoke `{slug}`"))
                .samples
                .clone();
            Spoke {
                slug: slug.clone(),
                variant: variant_of(slug, &meta.doc_format, &meta.format_version),
                name,
                mapping_version: meta.mapping_version.clone(),
                root: source.root.clone(),
                namespace: meta.root_namespace().map(str::to_string),
                identity: meta.identity.clone().unwrap_or_default(),
                ir: ir.clone(),
                source,
                contract,
                schema: meta.schema.clone(),
                samples,
            }
        })
        .collect()
}

/// Generates `spokes.rs`: the shared structs modules, a `mod <slug>` per spoke
/// (each `include!`ing its emitted file, or re-exporting a byte-identical
/// sibling per the dedup `plan`), the public `Spoke` enum, and the
/// `read`/`write` dispatch.
fn generate_dispatch(spokes: &[Spoke], plan: &SpokeDedupPlan) -> String {
    let mut out = String::new();
    out.push_str("// Generated spoke registry + dispatch. Do not edit by hand.\n");
    out.push_str(
        "// One entry per `config/mappings/*.toml`; names derive from `[meta].doc_format`.\n\n",
    );

    out.push_str("use einvoice_transformator::result::Diagnostics;\n");
    out.push_str("use hub::CompactHub;\n\n");

    // Structs modules shared by spokes with identical synthesized source models.
    for (name, _) in &plan.shared_modules {
        let _ = writeln!(out, "mod {name} {{");
        let _ = writeln!(
            out,
            "    include!(concat!(env!(\"OUT_DIR\"), \"/{name}.rs\"));"
        );
        out.push_str("}\n\n");
    }

    // Per-spoke generated module. A spoke whose generated code is byte-identical
    // to an earlier spoke's re-exports that module instead of duplicating it.
    for (spoke, module) in spokes.iter().zip(&plan.modules) {
        let _ = writeln!(out, "pub mod {} {{", spoke.slug);
        match module {
            SpokeModule::Alias(canonical) => {
                let _ = writeln!(out, "    pub use super::{canonical}::*;");
            }
            SpokeModule::Emit(_) => {
                let _ = writeln!(
                    out,
                    "    include!(concat!(env!(\"OUT_DIR\"), \"/{}.rs\"));",
                    spoke.slug
                );
            }
        }
        out.push_str("}\n\n");
    }

    // The public Spoke enum, with a variant per discovered spoke.
    out.push_str("/// A source/target format handled by a generated mapper.\n");
    out.push_str("///\n");
    out.push_str(
        "/// Variants are generated from each `config/mappings/*.toml`'s `[meta].doc_format`,\n\
         /// suffixed with `V<format_version>` (`XrechnungInvoiceV3_0_2`) when several\n\
         /// versions of one format are compiled.\n",
    );
    out.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
    // `V3_0_2`: the version's dots must stay visible (`3.0.2` is not `30.2`).
    out.push_str("#[allow(non_camel_case_types)]\n");
    out.push_str("pub enum Spoke {\n");
    for spoke in spokes {
        let _ = writeln!(out, "    /// `{}`", spoke.name);
        let _ = writeln!(out, "    {},", spoke.variant);
    }
    out.push_str("}\n\n");

    out.push_str("impl Spoke {\n");
    out.push_str("    /// Every spoke compiled into this build, in slug order.\n");
    out.push_str("    pub const ALL: &'static [Spoke] = &[\n");
    for spoke in spokes {
        let _ = writeln!(out, "        Spoke::{},", spoke.variant);
    }
    out.push_str("    ];\n\n");
    emit_str_accessor(
        &mut out,
        spokes,
        "name",
        "The spoke's display id (its source-model id from `[meta]`).",
        |spoke| &spoke.name,
    );
    emit_str_accessor(
        &mut out,
        spokes,
        "mapping_version",
        "The version of the mapping itself (`[meta].mapping_version`), as opposed\n\
         to the format version in `name`: which revision of a mapping a build carries.",
        |spoke| &spoke.mapping_version,
    );

    // The document identity every read checks and auto-detection matches.
    out.push_str(
        "    /// The identity a document must have to be read as this spoke: its\n\
         \x20\x20\x20\x20/// root element's namespace URI and local name, and its\n\
         \x20\x20\x20\x20/// `[meta.identity]` (profile, version, root attributes).\n",
    );
    out.push_str("    pub fn identity(self) -> &'static crate::identity::Identity {\n");
    out.push_str("        match self {\n");
    for spoke in spokes {
        let id = &spoke.identity;
        let attributes = id
            .attributes
            .iter()
            .map(|(name, values)| format!("({name:?}, &[{}])", str_list(values)))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "            Spoke::{} => &crate::identity::Identity {{ namespace: {:?}, root: {:?}, profile: {:?}, profiles: &[{}], version: {:?}, versions: &[{}], attributes: &[{attributes}] }},",
            spoke.variant,
            spoke.namespace,
            spoke.root,
            id.profile,
            str_list(&id.profiles),
            id.version,
            str_list(&id.versions),
        );
    }
    out.push_str("        }\n");
    out.push_str("    }\n\n");

    // The document's root XML element, from `[meta].root` — the primary
    // signature used to identify a source format without trial-parsing.
    emit_str_accessor(
        &mut out,
        spokes,
        "root",
        "The document's root XML element name, from `[meta].root`.\n\
         \n\
         Part of the spoke's `identity`, which every read checks.",
        |spoke| &spoke.root,
    );

    // The spoke's transformation contract: what it maps, what it requires on
    // write, what it declares it may lose. Transform analysis compares two.
    out.push_str(
        "    /// The spoke's transformation contract: the canonical keys it maps, the\n\
         \x20\x20\x20\x20/// write routes of its `required` nodes, and the loss it declares.\n",
    );
    out.push_str(
        "    pub fn contract(self) -> &'static crate::contract::TransformationContract {\n",
    );
    out.push_str("        match self {\n");
    for spoke in spokes {
        let _ = writeln!(
            out,
            "            Spoke::{} => &{},",
            spoke.variant,
            contract_static(spoke)
        );
    }
    out.push_str("        }\n");
    out.push_str("    }\n\n");

    // The schema-conformance declarations: the XSD the spoke's documents are
    // validated against, and the sample documents it reads.
    out.push_str(
        "    /// The XSD this spoke's documents are defined by, from `[meta.schema]`\n\
         \x20\x20\x20\x20/// (inherited by a CIUS); `None` when the mapping declares none.\n",
    );
    out.push_str("    pub fn schema(self) -> Option<&'static crate::conformance::Schema> {\n");
    out.push_str("        match self {\n");
    for spoke in spokes {
        let schema = match &spoke.schema {
            None => "None".to_string(),
            Some(schema) => format!(
                "Some(&crate::conformance::Schema {{ xsd: {:?}, catalog: {}, known_gaps: &[{}], refuses: &[{}] }})",
                schema.xsd,
                match &schema.catalog {
                    Some(catalog) => format!("Some({catalog:?})"),
                    None => "None".to_string(),
                },
                str_list(&schema.known_gaps),
                str_list(&schema.refuses)
            ),
        };
        let _ = writeln!(out, "            Spoke::{} => {schema},", spoke.variant);
    }
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    /// The sample documents this spoke reads, from `[[meta.samples]]`:\n\
         \x20\x20\x20\x20/// workspace-relative paths, each to be schema-valid itself and to\n\
         \x20\x20\x20\x20/// round-trip through every spoke with a schema.\n",
    );
    out.push_str("    pub fn samples(self) -> &'static [&'static str] {\n");
    out.push_str("        match self {\n");
    for spoke in spokes {
        let _ = writeln!(
            out,
            "            Spoke::{} => &[{}],",
            spoke.variant,
            str_list(&spoke.samples)
        );
    }
    out.push_str("        }\n");
    out.push_str("    }\n");

    out.push_str("}\n\n");

    emit_routes(&mut out, spokes);

    for spoke in spokes {
        let _ = writeln!(
            out,
            "/// The embedded transformation contract of `{}`.\nstatic {}: crate::contract::TransformationContract = {};\n",
            spoke.name,
            contract_static(spoke),
            render_contract(&spoke.contract, "crate::contract")
        );
    }

    // read dispatch: source bytes -> CompactHub.
    // The bytes are dropped once parsed: an owned input is freed before the
    // reader builds the hub, and the source record holds the values alone.
    out.push_str("/// Deserializes `bytes` for `spoke` and runs its generated reader; owned\n");
    out.push_str("/// bytes are freed as soon as they are parsed.\n");
    out.push_str(
        "pub fn read(spoke: Spoke, bytes: std::borrow::Cow<'_, [u8]>, diagnostics: &mut Diagnostics) -> Result<CompactHub, quick_xml::DeError> {\n",
    );
    out.push_str("    match spoke {\n");
    for spoke in spokes {
        let _ = writeln!(
            out,
            "        Spoke::{v} => {{\n            let source = {s}::from_xml(&bytes)?;\n            drop(bytes);\n            Ok({s}::read(source, diagnostics))\n        }}",
            v = spoke.variant,
            s = spoke.slug
        );
    }
    out.push_str("    }\n");
    out.push_str("}\n\n");

    // write dispatch: CompactHub -> source XML. The hub is consumed: the writers
    // move its values into the target struct instead of cloning them.
    out.push_str("/// Runs `spoke`'s generated writer over `hub` and serializes to XML, into a\n");
    out.push_str("/// buffer reserved for `capacity` bytes.\n");
    out.push_str(
        "pub fn write(spoke: Spoke, hub: CompactHub, capacity: usize, diagnostics: &mut Diagnostics) -> Result<String, quick_xml::SeError> {\n",
    );
    out.push_str("    match spoke {\n");
    for spoke in spokes {
        let _ = writeln!(
            out,
            "        Spoke::{v} => {s}::to_xml(&{s}::write(hub, diagnostics), capacity),",
            v = spoke.variant,
            s = spoke.slug
        );
    }
    out.push_str("    }\n");
    out.push_str("}\n\n");

    out
}

/// Emits the public `Route` enum: a variant per `[meta.route]` name, its
/// members, and `pick`, which tests the members' `when`s against the hub and
/// falls back to the default (E122 has checked there is exactly one, and
/// that no two `when`s can hold together).
fn emit_routes(out: &mut String, spokes: &[Spoke]) {
    let mut routes: BTreeMap<&str, Vec<&Spoke>> = BTreeMap::new();
    for spoke in spokes {
        if let Some(route) = &spoke.ir.meta.route {
            routes.entry(route.name.as_str()).or_default().push(spoke);
        }
    }
    // The default last: `pick` returns it when no member's `when` holds.
    for members in routes.values_mut() {
        members.sort_by_key(|s| s.ir.meta.route.as_ref().is_some_and(|r| r.when.is_none()));
    }
    out.push_str(
        "/// A target name several spokes answer to (`[meta.route]`): the hub of the\n\
         /// document being written picks the member.\n",
    );
    out.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum Route {\n");
    for name in routes.keys() {
        let _ = writeln!(out, "    /// `{name}`\n    {},", pascal_of(name));
    }
    out.push_str("}\n\nimpl Route {\n");
    out.push_str("    /// Every route compiled into this build, by name.\n");
    out.push_str("    pub const ALL: &'static [Route] = &[\n");
    for name in routes.keys() {
        let _ = writeln!(out, "        Route::{},", pascal_of(name));
    }
    out.push_str("    ];\n\n");
    out.push_str("    /// The name callers ask for.\n    pub fn name(self) -> &'static str {\n        match self {\n");
    for name in routes.keys() {
        let _ = writeln!(out, "            Route::{} => {name:?},", pascal_of(name));
    }
    out.push_str("        }\n    }\n\n");
    out.push_str("    /// The member spokes, the default last.\n    pub fn members(self) -> &'static [Spoke] {\n        match self {\n");
    for (name, members) in &routes {
        let list: Vec<String> = members
            .iter()
            .map(|s| format!("Spoke::{}", s.variant))
            .collect();
        let _ = writeln!(
            out,
            "            Route::{} => &[{}],",
            pascal_of(name),
            list.join(", ")
        );
    }
    out.push_str("        }\n    }\n\n");
    out.push_str(
        "    /// The member whose `when` holds for `main`, else the default.\n    \
         pub(crate) fn pick(self, main: &CompactHub) -> Spoke {\n        match self {\n",
    );
    for (name, members) in &routes {
        let _ = writeln!(out, "            Route::{} => {{", pascal_of(name));
        for spoke in members {
            match spoke.ir.meta.route.as_ref().and_then(|r| r.when.as_ref()) {
                Some(when) => {
                    let _ = writeln!(
                        out,
                        "                if {} {{\n                    return Spoke::{};\n                }}",
                        when_expr("main", when),
                        spoke.variant
                    );
                }
                None => {
                    let _ = writeln!(out, "                Spoke::{}", spoke.variant);
                }
            }
        }
        out.push_str("            }\n");
    }
    out.push_str("        }\n    }\n}\n\n");
}

/// `items` as the elements of a Rust string-slice literal (`"a", "b"`).
fn str_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("{item:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The name of the `static` holding a spoke's embedded contract
/// (`UBL_INVOICE_CONTRACT`).
fn contract_static(spoke: &Spoke) -> String {
    format!("{}_CONTRACT", spoke.slug.to_uppercase())
}

/// Emits a `pub fn <method>(self) -> &'static str` accessor on `Spoke` whose arms
/// map each spoke to the string literal `value(spoke)`. `doc` may be multi-line;
/// each line becomes a `///` line. Shared by the `name` / `root` accessors so the
/// two scalar accessors don't each hand-roll the same match.
fn emit_str_accessor(
    out: &mut String,
    spokes: &[Spoke],
    method: &str,
    doc: &str,
    value: impl Fn(&Spoke) -> &str,
) {
    for line in doc.lines() {
        let _ = writeln!(out, "    /// {line}");
    }
    let _ = writeln!(out, "    pub fn {method}(self) -> &'static str {{");
    out.push_str("        match self {\n");
    for spoke in spokes {
        let _ = writeln!(
            out,
            "            Spoke::{} => {:?},",
            spoke.variant,
            value(spoke)
        );
    }
    out.push_str("        }\n");
    out.push_str("    }\n\n");
}

/// `PascalCase` enum-variant id from a meta `doc_format` (e.g. `ubl-invoice` →
/// `UblInvoice`).
/// The public `Spoke` variant of the spoke with module id `slug`: the
/// `PascalCase` `doc_format`, plus `V<format_version>` with each run of
/// non-alphanumerics as `_` when the loader version-qualified the slug
/// (several versions of the format are compiled).
fn variant_of(slug: &str, doc_format: &str, format_version: &str) -> String {
    let base = pascal_of(doc_format);
    if einvoice_dsl::slug_of(doc_format).is_ok_and(|bare| bare == slug) {
        return base;
    }
    // `v3.0.2` → `v3_0_2`; the `v` keeps a leading digit a valid identifier.
    let version = einvoice_dsl::slug_of(&format!("v{format_version}"))
        .unwrap_or_else(|e| panic!("{}", e.message));
    format!("{base}V{}", &version[1..])
}

fn pascal_of(doc_format: &str) -> String {
    let mut out = String::new();
    let mut at_word_start = true;
    for c in doc_format.chars() {
        if c.is_ascii_alphanumeric() {
            if at_word_start {
                out.push(c.to_ascii_uppercase());
            } else {
                out.push(c);
            }
            at_word_start = false;
        } else {
            at_word_start = true;
        }
    }
    out
}

/// Panics with every error-severity diagnostic — from any stage, `validate`
/// included — if the compile was not clean. This is the build-time enforcement
/// of "fail at build time": the build cannot emit code the `xtask` dev CLI
/// (`cargo run -p einvoice-dsl -- check`) would reject.
fn assert_clean(out: &CompileOutput) {
    let errors: Vec<String> = out
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| {
            let node = d.source_node.as_deref().unwrap_or("-");
            format!(
                "[{}] {} ({node}): {}",
                d.severity.as_str(),
                d.code,
                d.message
            )
        })
        .collect();
    assert!(
        errors.is_empty(),
        "mappings did not compile clean:\n{}",
        errors.join("\n")
    );
}
