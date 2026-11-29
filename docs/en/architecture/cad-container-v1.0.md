# CAD containers and the SolidCraft adapter boundary

[Tiếng Việt](../../vi/architecture/cad-container-v1.0.md) · [Documentation](../index.md)

A `.circad` document stores an authoritative CAD design and its native
payloads. A `.cir3d` assembly owns placement, instance transforms, hierarchy,
placement constraints, and references to registered models. CAD-local
components and assembly joints belong to the CAD design. A `.cirpkg` moves
the registered documents and assets together. Their storage and version
rules are defined by [Project Format 1.1](../../../spec/1.1/README.md).

## Use the container boundary

Enable the `package` Cargo feature for the CAD container APIs. Use
`cad::inspect` or `CadReader::open` on a seekable source for archive and
design metadata. Stream required verification before adopting or moving
a known CAD design. Use `CadReader` to read the exact owner JSON bytes,
copy required blobs or check an optional cache against the expected owner
identity. The writer accepts owner-produced
document bytes and native blobs. It deduplicates equal payloads with the same
encoding in one container. Keep the input stable while inspecting or copying.

Opt in to Manifest 1.1 to register a `.circad` document. Use
`DocumentEntry::declare_cad_container` to mark its representation. Format Core
reuses the project resource graph, byte revisions, staged publication,
recovery and package verification. Use exact-byte transfer for content the
owner cannot safely rewrite. Retain legacy `.circad` assets for ordinary
transport, or explicitly promote a compatible asset while retaining its ID,
path and exact bytes.

Register an exact `CadCodecKey` with `CodecRegistry::register_cad` for
owner validation and authoring. The key names the container version, domain
schema format and domain schema version. A structurally verified container
still needs the owner to validate its features, references and native
encodings. Register explicit source and target migration edges using
`CodecRegistry::register_cad_migration`. The owner's qualification determines
what can be edited or migrated without loss.

## Map SolidCraft representations in the future owner

These mappings describe the future `cirnet-cad` adapter contract. The storage
foundation preserves payloads and references. It supplies no modeling, solver,
geometry evaluation or conversion capabilities.

| SolidCraft input | Requirements for the future adapter |
| --- | --- |
| `.sc` ZIP design and older `.solidcraft` or plain JSON designs | Detect by bytes and explicit format tags. Recognize the upstream `solidcraft-container/1` header and supported legacy tags. Preserve the original source when migration or round-trip fidelity is uncertain. Build a CIRNET header and inventory around verified payloads. |
| `solidcraft/N` document JSON, legacy `solvecraft/N` and untagged v1 | Record the family as `schema.format` and its version as `schema.version`. For example, adapt `solidcraft/N` to family `solidcraft` and numeric version string `N`, retaining `format_pending` in the document bytes. Preserve the exact JSON where no adaptation is needed, including unknown fields and numeric precision. Qualify owner migrations against recognized versions and pending changes. |
| Parametric design | Preserve sketches, geometry constraints, dimensions, parameters, expressions, configurations, components, joints, materials and appearances, including face assignments. Preserve feature order, timeline state, dependencies, stable IDs and persistent geometry names. Test references across an explicit migration. |
| `step_blob`, `mesh_blob`, `image_blob` and other owner source references | Reconcile the entire authoritative source reference set with the container inventory. Keep exact STEP, mesh, import records and image bytes and their encodings. Upstream `blobs/<sha256>.<encoding>` paths can be retained when the owner confirms their encoding. If adapting a path, qualify exact and reversible reference mapping. |
| Native body encoding | Preserve exact upstream native B-rep data. The reviewed body envelope signature is `SCBREP05` and includes geometry schema 4. Binary body envelopes and geometry schemas are independent of the CAD document and container versions. Import a native body as required content only when the owner's document declares it authoritative. |
| `cache/preview.*` and `cache/model.json` with `cache/bodies.bin` | Preserve or regenerate compatible derived payloads through the owner. Bind the cache to the authoritative design digest, required blobs and supported producer, kernel, encoding and evaluation inputs. Upstream and CIRNET cache metadata require an explicit mapping. Recompute when compatibility or validity cannot be established. |
| STEP and GLB interchange | Keep exact STEP sources when they are design inputs. The owner will define qualified STEP B-rep and assembly import/export and GLB visualization exchange with units, axes, occurrences, appearance and loss reporting. Preserve the authoritative parametric design independently. |

A future export adapter reconstructs the upstream container only when the
owner has verified the source format, version, features, references and binary
encodings. Qualification needs licensed fixtures with exact-field, reference,
precision, binary and round-trip checks. Shared ZIP member names establish
a storage convention. Import and export each require owner qualification.

## Storage qualification

The native test harness reconstructs a SolidCraft storage archive from its
verified CIRNET document and indexed parts. It preserves the exact document,
header, blob references, drawings and plugin bytes where present. The
original archive is retained separately for byte-exact fallback. Unknown
headers and sidecars, signed content without provenance validation and
unresolved required references need opaque preservation. Format does not
assign owner capabilities to these files.

The qualified upstream revision retains the container family and existing
native envelope identifiers. It adds coverage for configuration suppression
of joints and timeline folders, records Frame Member end state in model
evaluations, and changes handling of signed saves and provenance. Keep
`format_pending`, the authored configuration data and provenance bytes
intact. The test drops recognized preview, model and thumbnail sidecars
from the reconstructed archive and preserves them in the original bytes.
Mapped cache reuse requires owner validation of upstream version, payload
digests, producer, kernel, evaluation source and applicable platform.

SolidCraft defaults to a 256 MiB design file limit, 10,000 entries and a
768 MiB expanded budget, with a 512 MiB per-part limit for STEP, mesh and
`.records`. The registered CIRNET CAD path caps the archive at 512 MiB,
the CAD document at 32 MiB, and the ZIP at 8,192 members and a 2,048:1
compression ratio by default. The applicable profile must pass all limits.
Both use bounded ZIP handling. Preserve the source as an opaque asset
where supported if a compatible archive cannot be written.

## Reviewed upstream material

The SolidCraft reference is commit
`e4b5b7f515939909d9eb6460c81b57c97b9451f6`. The architecture guidance uses
its design layout, migration model, content-addressed blobs and separate
preview and evaluated model caches. The upstream workspace declares MIT OR
Apache-2.0 for code. Branding, icon artwork and third-party material retain
their own terms. Review rights and attribution for each future fixture or
source reuse. This documentation uses the upstream sources as references.

- [Design container](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/docs/design-container.md) · [Native B-rep](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/docs/native-brep.md)
- [Format reader, writer and version framework](https://github.com/tangency-labs/solidcraft/tree/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/format) · [Document versions](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/doc/src/format.rs) · [Blob representation](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/doc/src/blob.rs) · [Design I/O and compatibility tests](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/io/src/design.rs)
- [Project notice](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/NOTICE) · [MIT](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/LICENSE-MIT) · [Apache-2.0](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/LICENSE-APACHE) · [Brand licence](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/LICENSE-BRAND) · [Attribution](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/ATTRIBUTION.md) · [Third-party licences](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/THIRD-PARTY-LICENSES.txt)
