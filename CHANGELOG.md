# Changelog

All notable changes to KrabInvoice. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
[Semantic Versioning](https://semver.org/) as defined in
[README › Versioning and stability](README.md#versioning-and-stability).
Changes to the mapping DSL are listed under **DSL** in each release.

## [Unreleased]

### DSL

- **Added** routes (#48): `[meta.route]` with a `name` makes a spoke a
  member of a target name several spokes share, and its `when` (root hub
  keys, in the condition forms of `match`) says which documents it writes.
  `to=ubl` then writes a UBL `CreditNote` for a credit note and an `Invoice`
  for anything else, once a CreditNote spoke joins the route. `ubl.toml` is
  the default of route `ubl`. Exactly one member has no `when`, and the
  members' `when`s must exclude each other; misuse is E122. The engine takes
  a `Target` (a `Spoke` or a `Route`) where it wrote to a `Spoke`; a `Spoke`
  still converts into one.

- **Added** codec settings `rounding` (`half_up`, `half_even`, `down`, `up`)
  on a `fraction_digits` codec, which rounds a value with too many digits
  instead of refusing it, and `max_length` on a text codec, which refuses a
  longer value on write (`VALUE_TOO_LONG`) and warns on read; a codec may be
  `max_length` alone. `[meta.defaults]` sets both for a whole mapping,
  inherited key by key; a codec's own setting wins. Nothing is rounded or
  limited without a setting.
- **Added** lifted keys: inside a collection, `canonical_key = "$root.Key"`
  (or `"$parent.Key"`) maps a key of the enclosing scope. Every occurrence
  must agree on it (`SCOPE_DISAGREE`; `multiple = "first"` keeps the first
  with a warning), and the writer puts it into every occurrence, writing one
  when the collection has no items. Misuse is E136.
- **Added** `match` conditions beyond a literal: a list (`["50", "130"]`,
  written back as its first value), presence (`{ present = true }` /
  `false`) and a reference to a root value of the same document
  (`"$root.TaxCurrency"`). An empty list or a reference in a list is E092; a
  reference to no root node, to several (alternatives), or to one with
  fallbacks, is E130; one beneath a repeated or matched element is E131. A
  list writes its first value unless the occurrence holds a listed one.
- **Added** alternatives: scalar nodes sharing a `canonical_key` with a
  `when` (a condition on hub keys, in the forms of `match`). On write the
  first whose `when` holds writes the value, a node without `when` is the
  default, and a value none takes is `NO_TARGET` (W140 warns at build time
  when there is no default). On read the first with a value supplies it,
  filling in its `when` values (`MULTIPLE_SOURCES` warns about a later one).
  A `when` on a constant writes it only while it holds. `placeholder` is
  written where a node wrote nothing and reads back as no value (a primary
  node's placeholder lets its fallbacks supply the value). Misuse is E130,
  E132 (also a pinned constant among alternatives) and E134; E013 no longer
  applies to alternatives. A `constant` or `placeholder` longer than the
  node's `max_length` is E061 / E134, and a `clone_of` copy longer than its
  limit warns `VALUE_TOO_LONG` on read.
- **Added** `[meta.defaults] no_target = "warn"`: a value no alternative
  takes is dropped with a `NO_TARGET` warning instead of refusing the
  document, and W140 is not reported; `--check` counts such a value as
  dropped (only the unplaced values: any other change of that key still
  fails). `placeholder` may be a list: its first value is written, and every
  value in it reads back as none.
- **Changed** `join_with` alone implies `multiple = "join"`; E040 now only
  reports `join` without a separator, or a separator with another policy.
- **Changed** the FatturaPA text nodes use length-limited codecs
  (`fatturapa-text-60` … `fatturapa-text-1000`, after the XSD's
  `String<n>LatinType`): an over-length value is refused instead of
  producing a document the schema rejects.
- **Changed** the schema files a mapping declares (`[meta.schema]` `xsd` and
  `catalog`) need not exist at build time: nothing is built from them. Their
  paths must still stay in the workspace (E100), and the samples
  (`[[meta.samples]]`, `refuses`) must still exist. Without a declared schema
  file, `krab-cli --check` and the XSD test skip schema validation with a
  notice, as they do without `xmllint`.
- **Added** `write = "first"` on a lifted key: it is written into the first
  occurrence of its collection only, for a value the format allows once
  (UBL-SR-46). `write` on a node that lifts nothing is E136.

### Changed

- Every target format's XML is written by a generated writer: each source
  struct gets a `write_xml` (`einvoice-dsl` `codegen/source.rs`, escapes in
  `einvoice_transformator::xml`) that writes straight into the output, in
  place of quick-xml's serde serializer, which copied the document once per
  nesting level. The output is byte for byte the same (tested against the
  serializer on every sample and target). A conversion takes 18–33% less
  server CPU, and peak memory drops most where the output is large:
  FatturaPA → Factur-X from 14.7× to 9.3× of the body (glibc, 1 MB). That
  route could exceed the default 12× reservation before; it now stays
  inside it. A FatturaPA-free deployment can now set `KRAB_MEM_BLOWUP=6`
  (was 9).
- Every source format's XML is read by a generated reader too: each source
  struct gets a `read_xml`, a pull reader over quick-xml's events, in place
  of quick-xml's serde deserializer. It reads what the deserializer read
  (tested against it on every sample, the corpus and edge cases) about
  twice as fast: a document round trip takes 28–39% fewer instructions. A
  mapping edit rebuilds the binaries in about a fifth less time (perf
  profile), and each binary is 2.5 MB smaller.
- The XML of a source format is read into, and written from, a compact
  record instead of one struct per element: the values side by side in one
  buffer, each tagged with a number the generated code gives the node from
  the mapping (`einvoice_transformator::record`). Absent elements, empty
  containers and the struct and `Vec` headers no longer take memory. For a
  UBL invoice of 10,000 lines the source record is 2.2 MB instead of
  10.7 MB, the target record 4.3 MB instead of 9.8 MB, and a conversion
  makes 18 allocations per line instead of 44. The serde derives are gone
  from the generated code (quick-xml stays for parsing); refusals of
  malformed XML are worded as quick-xml's deserializer worded them, which
  a test records on 26 edge cases.
- The server and the CLI free the uploaded document as soon as it is
  parsed, before the hub is built (`Engine::to_hub_owned`,
  `Engine::transform_owned`), so the raw upload and the hub are never in
  memory together. With the compact records, peak memory per request
  (fresh server, idle excluded) for a UBL invoice of 10,000 lines (14.5 MB)
  is 24.8 MB instead of 33.5 MB (glibc) and 16.8 MB in the Docker image
  (musl), 1.2× the upload. From 1 MB the worst route, FatturaPA →
  Factur-X, peaks at 6.7× the upload (glibc) and 3.9× (musl), every other
  source at 3.4× and 2.2× at most; the command line needs 103–164 MB
  instead of 255–298 MB for an invoice of 100,000 lines. The default
  `KRAB_MEM_BLOWUP=12` is unchanged; a FatturaPA-free deployment can now
  set `KRAB_MEM_BLOWUP=4` (was 6). docs/PERFORMANCE.md, its charts and the
  blowup guidance are updated.
- A conversion keeps the canonical hub's repeated items (invoice lines, VAT
  breakdown, allowances and charges, …) packed between the reader and the
  writer, as the source records keep a document's values: one buffer per
  collection instead of a struct per item (`einvoice_transformator::record::Packed`).
  The hub of a UBL invoice of 10,000 lines takes 2.0 MB instead of 9.4 MB,
  of a FatturaPA one 0.8 MB instead of 7.7 MB. `MainKey` is unchanged, its
  keys included: `Engine::to_hub` returns it and `Engine::from_hub` takes it,
  converting to and from the packed form; `Engine::transform`,
  `Engine::transform_owned` and the server (which now calls
  `transform_owned`) never build it. The derivation rules read the packed
  items and decode only those they fill. Peak memory per request (fresh
  server, idle excluded), 10,000 lines: glibc 18–28% lower on every route
  but those into FatturaPA (UBL → UBL 24.8 → 19.2 MB, FatturaPA → UBL 16.7
  → 12.1 MB); musl (Docker image) unchanged except FatturaPA → FatturaPA,
  8.9 → 5.1 MB. From 1 MB the worst route peaks at 4.9× the upload (glibc,
  was 6.7×); four 15 MB invoices at once take 73 MB instead of 81 MB. The
  server's CPU per request rises 4–9% for UBL and up to 15% for a 1 MB
  FatturaPA invoice whose lines the rules fill. Outputs and diagnostics are
  byte-identical to the build before on every sample, the corpus and the
  edge cases, for every target.
- The default `KRAB_MEM_BLOWUP` is 6 instead of 12. With the packed hub the
  worst measured route peaks at 4.9× the upload (glibc, 4.2× in the Docker
  image), so the server books half as much memory per request: twice as many
  large invoices run at once from the same budget, and the largest invoice
  accepted is 1/12 of the container's memory instead of 1/24 (about 170 MB
  for 2 GB). `KRAB_MEM_BLOWUP=4` still suits a FatturaPA-free deployment;
  every other source peaks at 3.0× at most. docs/PERFORMANCE.md is
  re-measured: throughput, scaling, single-invoice time and memory, under
  load and overload, on copies of the EN 16931 example invoice (the OASIS
  example lacks fields that XRechnung, Peppol and FatturaPA require). One
  core converts about 4,100 typical invoices per second; a 100,000-line
  invoice (152 MB) takes 1.4 s and 170–220 MB on the command line.
- The bundled mappings read repeated payment means: UBL `PaymentMeans`, CII
  `SpecifiedTradeSettlementPaymentMeans` and FatturaPA `DettaglioPagamento`
  are the new hub collection `CreditTransfers` (BG-17, one item per
  account), so `PaymentAccountIdentifier`, `PaymentAccountName` and
  `PaymentServiceProviderIdentifier` move into it. The payment means code,
  text, remittance information, card, mandate, due date and amount stay
  invoice-level keys, lifted out of each occurrence. A document with several
  accounts was refused with a duplicate-field error before.
- The bundled mappings read BT-111, the VAT total in the VAT accounting
  currency (hub key `TaxTotalAmountInTaxCurrency`): in UBL the `TaxTotal`
  without `TaxSubtotal` in the `TaxCurrencyCode`, in CII the `TaxTotalAmount`
  whose `currencyID` is the `TaxCurrencyCode`. A UBL document with both
  totals was refused with a duplicate-field error before. Without a
  `TaxCurrencyCode`, BT-111 is dropped on write with a `NO_TARGET` warning
  (`[meta.defaults] no_target = "warn"` in `ubl.toml` and `cii.toml`), never
  written as a second BT-110.
- FatturaPA writes BT-49, the buyer's electronic address: an SdI recipient
  code (scheme `0205` or `0201`) as `CodiceDestinatario`, a certified mailbox
  (scheme `EM`) as `PECDestinatario` with `CodiceDestinatario` `0000000`. An
  address of another scheme is dropped with a `NO_TARGET` warning, and
  `CodiceDestinatario` stays `0000000`. A recipient code longer than seven
  characters is refused (`VALUE_TOO_LONG`). Read back, `0000000` and `XXXXXXX`
  are no address.
- `krab-server` renders every `GET /analyze` report once at startup and
  answers from that (about 1.5 ms of CPU per request on the async worker
  before, now a lookup); the responses are unchanged (#37).
- A source that repeats an element its mapping reads once (a FatturaPA
  batch of several `FatturaElettronicaBody`, say) is refused with a message
  naming the element and why, instead of serde's ``duplicate field `…` ``
  (#50).
- The third-party XSDs are no longer in the repository:
  `scripts/fetch-schemas.sh` downloads them, pinned to a commit and verified
  against `testfiles/xsd/SHA256SUMS`, and CI runs it. The OASIS UBL 2.1
  example invoice (`testfiles/UBL-Invoice-2.1.xml`) is removed;
  `testfiles/en16931-full-ubl.xml` remains the UBL sample.

- Licensing: the KrabInvoice Configuration Exception (`LICENSE-EXCEPTION`),
  an additional permission under section 7 of the AGPL. Building with your
  own configuration directory is not a modification of KrabInvoice, and that
  configuration and the code generated from it need not be part of the
  Corresponding Source.
- Licensing: the repository is [REUSE](https://reuse.software/) 3.3
  compliant. `REUSE.toml` records every file's copyright and license,
  including the vendored third-party schemas, and `LICENSES/` holds the
  license texts; CI and pre-commit run `reuse lint`.
- The sample invoices (`testfiles/en16931-full-*.xml`,
  `testfiles/xrechnung-3.0.2-beispiel.xml`) are replaced by fictitious
  invoices written for KrabInvoice, covering the same business terms. They
  are no longer based on the KoSIT XRechnung test suite, so they fall under
  the repository's own license and `LICENSES/Apache-2.0.txt` is removed.

### Added

- `krab-server` keeps a worker free for small invoices: bodies of
  `KRAB_SMALL_BYTES` (default 256 KB) or more take at most `KRAB_WORKERS - 1`
  transform slots, in arrival order, once their upload is read. Beside eight
  15 MB uploads on 4 workers, a typical invoice is answered in 1.9 ms
  (median, 4.2 ms slowest 1%) instead of 142 ms, at 4,150 instead of 56 per
  second. While only large invoices arrive one worker idles (15 MB invoices
  21.4/s instead of 27.8); setting `KRAB_SMALL_BYTES` above the largest
  invoice turns this off (#35).
- `Engine::from_hub_with_capacity` writes into an output buffer reserved
  up front. `Engine::transform` and the server's `/transform` reserve 1.5×
  the input size, so a large output is no longer built by repeated doubling
  (#36).
- A transformation correctness test
  (`crates/einvoice-interfaces/tests/transformation_correctness.rs`). It reads
  source and output through the EN 16931 syntax bindings rather than the
  mappings, so it catches a mapping that reads and writes a term on the same
  wrong element, and checks the EN 16931 totals rules, FatturaPA's
  per-rate totals, determinism, idempotence and path independence. Known
  engine issues are listed in the test and fail it once they are fixed.
- `scripts/fetch-corpus.sh` fetches the KoSIT XRechnung test suite and the
  Peppol BIS Billing 3.0 examples, pinned and checksummed, into
  `testfiles/corpus/` (not in the repository). With
  `KRAB_CORPUS_DIR=testfiles/corpus`, the correctness test runs them too.
- Schematron validation in CI and pre-commit: `scripts/validate-documents.sh`
  writes every sample and corpus document with the UBL, XRechnung, Peppol
  and Factur-X spokes and validates the result with `einvoice-validate`
  (crate `einvoice-cli`): the XML schema, then the official rules (CEN
  EN 16931 1.3.17, XRechnung 3.0.2, Peppol BIS Billing 3.0.22, Factur-X
  1.09.2), pinned and checksummed. FatturaPA has no official Schematron.

### Fixed

- Diagnostics no longer outgrow the server's memory reservation (#89). A
  document of many empty repeated elements (20,000 empty UBL invoice lines:
  280,000 `REQUIRED_MISSING`) peaked at up to 482 times its size and gave
  37.7 MB `422` bodies. `Engine::new()` (the server, `--check`, library
  users) now keeps one diagnostic per place in the mapping, with how often
  it occurred and its first three items:
  `error [REQUIRED_MISSING] InvoiceLine.ID: required value is missing (20000 items: 1, 2, 3, …)`.
  `krab-cli` (`Engine::with_full_diagnostics()`) keeps every occurrence and
  now names its item (`(item 5)`). `MappingDiagnostic` gains `count` and
  `items`; generated readers and writers take a `&mut Diagnostics`.
- The UBL mappings (and XRechnung and Peppol, which inherit them) wrote the
  payment means text (BT-82), the card (BG-18) and the mandate (BT-89,
  BT-91) into every `PaymentMeans` of an invoice with several accounts,
  which UBL-SR-46, -54 and -55 forbid. They go into the first only
  (`write = "first"`).

### Documentation

- README: "Using KrabInvoice" — the web API with your own configuration as
  the recommended deployment, and changes to KrabInvoice go upstream or are
  published.

## [1.0.0] — 2026-10-06

The first stable release: the mapping DSL, the library API, the `krab-cli`
command line and the `krab-server` HTTP API are now covered by semantic
versioning. The bundled mappings remain demos (see the README's disclaimer).

### DSL

- **Added** `check` on `sum` / `add` rules in `derivations.toml`
  (`"warning"` by default, `"error"` or `"off"`): a total the document carries
  is recomputed by its rule, and a contradiction is reported as
  `VALUE_INCONSISTENT` (#44). Derivation sums and arithmetic use checked
  decimal operations: an overflowing result derives nothing and an
  overflowing check is reported, instead of panicking.
- **Added** `skip_negative` on `add` rules: a negative result derives
  nothing. The bundled BR-CO-16-for-the-paid-amount rule uses it, so a wrong
  amount due is reported rather than balanced by a negative prepayment.
- **Added** several versions of one format: mappings may share a `doc_format`
  with different `format_version`s; their slugs and `Spoke` variants are then
  version-qualified (`XrechnungInvoiceV3_0_2`), and a sample `source` naming
  the shared bare `doc_format` is ambiguous (E101) (#24).
- **Added** `KRAB_CONFIG_DIR`: the build compiles the configuration directory
  it names (absolute path), so mappings can live outside this repository; an
  empty value selects the bundled `config/` (#23).

### Added

- Source documents in UTF-16, ISO-8859-1, windows-1252 and US-ASCII are
  transcoded to UTF-8 before reading (`EngineError::Encoding` for others)
  (#45).
- `krab-cli --version` / `-V`, `krab-server --version` and `GET /version`:
  the engine version and every compiled mapping with its `mapping_version`;
  `Spoke::mapping_version()`.
- `krab-server`: `KRAB_REQUEST_TIMEOUT_SECS` (default 300, `408`) bounds the
  whole request body, `KRAB_QUEUE_TIMEOUT_SECS` (default 60, `503` +
  `Retry-After`) the wait for a memory reservation (#47).
- Dockerfile: `--build-arg KRAB_CONFIG_DIR=<dir>` compiles your own mappings;
  `linux/arm64` builds; cached dependency builds.
- CI: dependency policy (`cargo deny`), the minimum supported Rust version,
  a build with a custom two-version configuration, and the Docker images with
  a smoke test; third-party actions pinned by commit.
- `SECURITY.md`, this changelog, and the README sections *Disclaimer*,
  *Using your own mappings* and *Versioning and stability*.

### Changed

- A format name that matches several compiled formats — a bare name
  (`xrechnung-invoice`) shared by several versions, a display name equal to
  another's bare prefix, or display names differing only in case — is refused
  with the list of matches (exit 64 / `400`) instead of resolving to the first
  one (#24).
- `krab-server` query parameters are URL-decoded (`to=xrechnung-invoice%3A3.0.2`),
  and a repeated parameter is a `400` (#43).
- Minimum supported Rust version: 1.88 (`rust-version`).
- The workspace crates are `publish = false` and declare
  `license = "AGPL-3.0-or-later"`.
- Licensing: KrabInvoice is AGPL-3.0-or-later, except the `config/`
  directory (demo mappings, codecs, calculation rules), which is now
  CC0-1.0 (`config/LICENSE`), so mappings derived from the demos carry
  whatever license their authors choose.
- `crossbeam-epoch` (benchmark dependency) updated past RUSTSEC-2026-0204.

### Fixed

- `krab-server --healthcheck` probes the bound address instead of always
  `127.0.0.1` (#46).
- A slow client trickling its upload could hold its memory reservation, up to
  the whole budget, indefinitely (#47).
- A carried total that contradicts the derived ones (the engine itself could
  write e.g. a total with VAT unequal to total without VAT + VAT) was written
  silently (#44).

## [0.1.0]

Development versions before the first release.

[Unreleased]: https://github.com/Famoto/InvoiceKrab/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/Famoto/InvoiceKrab/releases/tag/v1.0.0
