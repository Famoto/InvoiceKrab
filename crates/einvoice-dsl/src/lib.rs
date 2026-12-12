//! Compile-time mapping DSL for the e-invoice hub transformation engine.
//!
//! This crate implements the **mapping compiler** for KrabInvoice's TOML mapping
//! DSL: it parses a spoke's TOML mapping file into typed source nodes, resolves
//! inheritance + disabled nodes + defaults into a normalized
//! [`MappingIr`](ir::MappingIr), derives the canonical hub from the union of
//! spoke `canonical_key`s, statically validates the result, exposes the IR to
//! static-analysis reports, and generates native Rust mapper code.
//!
//! The guiding principle is **fail at build time, not at runtime**: unknown TOML
//! keys, bad paths, fallback cycles, and type mismatches are all compile-time
//! errors; the runtime executes only generated Rust, never interpreted TOML.
//!
//! # Pipeline
//!
//! ```text
//! codecs + TOML mapping ─► parse ─► resolve(inherit, disabled, defaults)
//!              ─► derive hub ─► validate ─► MappingIr ─► reports / codegen
//! ```

pub mod alt;
pub mod codec;
pub mod codegen;
pub mod compile;
pub mod cond;
pub mod contract;
pub mod derive;
pub mod error;
pub mod hub;
pub mod ident;
pub mod identity;
pub mod ir;
pub mod loader;
pub mod meta;
pub mod multiple;
pub mod node;
pub mod normalize;
pub mod parse;
pub mod report;
pub mod resolve;
pub mod route;
pub mod source_model;
pub mod types;
pub mod validate;

pub use codec::{Codec, CodecTable, Pattern, Token, compile_pattern, parse_codecs};
pub use codegen::{
    SpokeDedupPlan, SpokeModule, generate_hub, generate_hub_with, plan_spoke_dedup, when_expr,
};
pub use compile::{CompileOutput, SpokeInput, compile};
pub use contract::{
    Collapse, KeyContract, RequiredRoute, Route, Selector, SpokeContract, check_required_routes,
    render_contract, spoke_contract,
};
pub use derive::{CheckLevel, Derivation, DerivationKind, check_derivations, parse_derivations};
pub use error::{ConfigError, Diagnostic, Severity};
pub use hub::{CanonicalField, CanonicalModel, CanonicalScope, canonical_scope_of, derive_hub};
pub use ir::{MappingIr, build_ir, build_ir_with};
pub use loader::{LoadOutput, LoadedSpoke, load_config, load_dir, slug_of, spoke_slug};
pub use meta::{IdentityMeta, MappingMeta, RouteMeta, SampleMeta, SchemaMeta};
pub use multiple::MultiplePolicy;
pub use node::{NodeId, RawNode, Scope, SourceNode};
pub use normalize::NormalizeOp;
pub use parse::{ParsedMapping, parse_mapping};
pub use report::{
    CoverageMatrix, FieldKey, Gap, coverage_matrix, covered_canonical_fields, fallback_graph,
    gap_report, render_coverage_markdown, required_canonical_fields,
};
pub use source_model::{
    FieldMeta, FieldType, PathError, ResolvedField, SourceModelMeta, StructMeta, resolve_path,
    resolve_path_from, synthesize_source_model,
};
pub use types::MappingType;
pub use validate::{ValidationInput, validate};
