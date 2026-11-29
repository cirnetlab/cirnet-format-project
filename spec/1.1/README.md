# CIRNET Project Format 1.1 and CAD Container 1.0

Status **unreleased candidate**. Project Manifest 1.1 and Package Profile 1.1
extend [Project Format 1.0](../1.0/README.md) for explicit CAD document
registration. The CAD container starts at 1.0. JSON Envelope 1.0, the Rust
crate version, each CAD domain schema, native blob encodings, and the preview
and model cache formats have independent versions.

## Project registration and package

[Manifest 1.1 schema](manifest.schema.json) ·
[Package inventory 1.1 schema](integrity.schema.json) ·
[JSON Envelope 1.0 schema](../1.0/document.schema.json)

A registered CAD container is a document entry with `kind` set to `cad`, a
locator ending in lowercase `.circad`, and
`extensions["cirnet.representation"]` set to `"cad-container"`. Its manifest
must use `format_version: "1.1"`. The
registry's `schema_version` matches `container.json`'s `schema.version` when
the container format is recognized. The domain codec is selected by CAD
container version, `schema.format` and `schema.version`.

All other manifest and JSON envelope rules from 1.0 carry forward. A 1.0
reader requires its original profile. Creating an ordinary manifest still
selects 1.0. Enable 1.1 explicitly during creation or with a next manifest
in `Project::apply_report`. The transaction API rejects a 1.1-to-1.0
downgrade. A legacy `.circad` asset can travel under either profile as
original bytes. An explicit promotion of a verified local asset to a
document preserves the original resource ID, locator, bytes and registry
extensions. The transaction checks the captured manifest and resource
revisions. It requires a 1.1 manifest.
Once registered, an assembly can reference the CAD resource by ID using
the existing resource graph.

The outer `.cirpkg` retains its 1.0 archive membership, portable paths,
integrity inventory and publication rules. Profile 1.1 uses `cirnet.package`
with `format_version: "1.1"` in `integrity.json` and carries Manifest 1.1.
An outer ZIP member for a registered CAD document uses the Stored method.
This makes its bounded byte extent seekable for inner container verification.
The outer inventory digest covers the entire exact `.circad` archive. The
outer and inner limits and integrity checks apply independently. A legacy
asset uses the existing opaque-asset transfer rules.

## CAD archive members

| Member | Status and meaning |
| --- | --- |
| `container.json` | Required UTF-8 JSON header and authoritative blob inventory |
| `document.json` | Required UTF-8 JSON object in the owner's exact serialized form |
| `blobs/<sha256>.<encoding>` | One required source or geometry payload per declared digest and encoding |
| `cache/preview.json` and `cache/preview.bin` | Optional preview metadata and binary display data |
| `cache/model.json` and `cache/bodies.bin` | Optional model cache metadata and binary evaluated geometry |

`container.json` contains the following required fields.

| Field | Value |
| --- | --- |
| `format` | `"cirnet.cad-container"` |
| `format_version` | `"1.0"` for this version |
| `schema` | Object with `format` and `version` strings identifying the domain schema |
| `document_sha256` | SHA-256 of the exact uncompressed `document.json` bytes |
| `required_blobs` | Array of objects with `sha256`, `encoding` and `bytes`, which is the exact uncompressed byte count |

Container versions use two decimal unsigned 32-bit components separated
by a dot, with no leading zeroes. Schema identifiers and versions each
use 1 to 128 visible ASCII bytes. To register an owner codec, use an ASCII
token that starts with a letter or digit and contains only letters, digits,
dots, underscores and hyphens.

Digest strings have 64 lowercase hexadecimal characters. Each encoding token
is 1 to 31 lowercase ASCII characters, starts with a letter or digit and
then uses letters, digits, `_` or `-`. The owner assigns a token to an exact
encoding, including its version where needed. The digest is computed on the
uncompressed binary payload. Equal payloads with the same encoding share a
single declaration and member. Equal digests with different encodings refer
to distinct members. Required members must match the inventory, byte counts,
ZIP CRC and SHA-256. Conflicting and duplicate declarations are invalid.

JSON members use the baseline [UTF-8 and structural rules](../1.0/README.md#deterministic-json)
with the CAD budgets below. The writer canonicalizes its header and cache
sidecars. It preserves the owner document as exact bytes, including unknown
fields, numeric spelling, order and whitespace. The owner correlates
payload-level references with the required inventory and validates domain
semantics, stable identities, units, precision and geometry encoding. Store large geometry in the binary members.

## Optional derived content

Each cache sidecar carries `identity`, `schema`, `document_sha256`,
`required_blobs`, `payload_sha256` and `payload_bytes`. The `schema` object
matches the header. Its `required_blobs` array repeats the complete header
inventory sorted by digest and encoding. The `identity` object contains
`format`, `version`, `producer`, `producer_version`, `encoding`,
`encoding_version`, `kernel`, `evaluation_source` and `evaluation_inputs`.
The last field is a SHA-256 digest. The other identity fields each use
1 to 256 visible ASCII bytes. The owner supplies the expected identity
and incorporates relevant settings, platform or build parameters into it.

A cache match requires the exact expected identity, authoritative schema,
document digest and required blob identities, and the exact payload length
and hash. Verify required content before using a cache. Missing pairs,
unsupported identities, mismatches and invalid optional data are cache
misses after archive-wide admission. Preservation-only containers also
report a cache miss. Corrupt or absent required data prevents adoption.
Previews are derived display data. Evaluated model caches require owner
interpretation and validation before any use beyond transport.

## ZIP32 and resource budgets

Use single-disk ZIP32, portable case-unique regular-file paths, and Stored or
Deflate data. Readers accept any entry order. The writer uses Stored members,
a fixed timestamp and regular-file attributes. It writes the header, the
document, blobs ordered by member path, the model pair and the preview
pair. A cache pair is written sidecar first when supplied. The writer
requires an empty seekable destination. Use staging and discard partial
output after an error. Reproducibility is byte-for-byte with the same
inputs and crate lock.

Local and central records agree on names, methods, flags, CRCs and sizes.
Only the UTF-8 flag and the Deflate option bits are permitted. ZIP64,
encryption, data descriptors, extra fields, comments, directories, unsafe
paths, duplicate or case-ambiguous names, file/directory collisions,
overlapping records, and undeclared gaps or prefix or trailing data are
invalid. Enforce archive-wide limits before accessing any cache.

| CAD limit | Default |
| --- | --- |
| Archive bytes | 2 GiB + 16 MiB, further bounded by ZIP32 |
| Total expanded bytes | 2 GiB |
| File entries | 8,192 |
| Central directory | 8 MiB |
| Per-member expansion ratio | 2,048:1 |
| Required blob or unknown member | 512 MiB |
| Header JSON | 4 MiB |
| Authoritative document JSON | 32 MiB |
| Optional cache JSON and payload | 1 MiB and 64 MiB |
| JSON depth and node count | 64 and 500,000 |

The CAD reader applies its own limits to the bounded seekable source and
streams hash verification and binary copies. The default registered CAD
archive limit is 512 MiB. The 32 MiB limit applies to its inner design JSON.
The ordinary JSON envelope retains its
8 MiB limit. SHA-256 establishes content consistency. Publisher identity,
access permission, electrical safety approval and execution authority
require their own controls.

## Compatibility and migration

Metadata inspection reads the archive structure and header. For a known
version it verifies the document JSON and its digest and checks required
blob presence and declared sizes. Required-content verification streams
the required binary payloads, also checking their exact hashes. A known
version with unfamiliar header fields or members stays preservation-only
after required-content verification. An unsupported version with the
recognized format identifier can travel as an opaque archive after archive
checks. Its inner payloads remain uninterpreted. The owner codec provides
domain validation and authoring capabilities at an exact supported version.
A payload schema the owner cannot edit remains eligible for exact-byte
transfer where the surrounding operation permits it.

Profile 1.0 continues to treat the marker as opaque extension data. An opt-in
transaction must preserve each existing document representation.

Manifest opt-in, a container-version change and a domain-schema change are
distinct transitions. Owner migration registration must authorize the exact
source and destination. The source codec must permit migration and the
target codec must permit writes. After verifying both containers and
resolving the exact edge, run the owner validators in this order: source,
transition, target. Each callback receives its seekable input positioned
at byte zero. A validation failure prevents publication. The foundation supports one container
version. For an authorized schema transition, use `WriteMode::Migrate`
and a new immutable locator.
Copying an original archive preserves local resource content. The CAD
owner qualifies domain and geometry compatibility. See the
[CAD architecture and adapter guidance](../../docs/en/architecture/cad-container-v1.0.md).

[CAD Container 1.0 metadata schema](cad-container.schema.json).
