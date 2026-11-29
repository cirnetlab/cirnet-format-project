# Engineering domain schemas

The following payload contracts use the existing
[JSON Document Envelope 1.0](../1.0/README.md) with the exact keys below. The
manifest still selects Project Profile 1.0 or 1.1 and owns the resource
registry. The envelope ID is the document's registered ID.

| Extension | Envelope kind | Envelope schema version | Payload schema |
| --- | --- | --- | --- |
| `.cirlib` | `library` | `cirnet-library-1.0` | [Library](cirnet-library-1.0.schema.json) |
| `.cirsch` | `schematic` | `cirnet-schematic-1.0` | [Schematic](cirnet-schematic-1.0.schema.json) |
| `.cir3d` | `assembly` | `cirnet-assembly-1.0` | [Assembly](cirnet-assembly-1.0.schema.json) |
| `.cirlib` | `library` | `cirnet-library-1.1` | [Authored library](cirnet-library-1.1.schema.json) |
| `.cirsch` | `schematic` | `cirnet-schematic-1.1` | [Authored schematic](cirnet-schematic-1.1.schema.json) |
| `.cir3d` | `assembly` | `cirnet-assembly-1.1` | [Authored assembly](cirnet-assembly-1.1.schema.json) |

## Wire contract

The Rust models in [engineering](../../src/engineering/mod.rs) generate the
Draft 2020-12 payload schemas. Run
`cargo run --locked --example engineering_schemas -- spec/engineering` to
refresh those files after an intentional contract change. Schema validation
checks shape. The Rust implementation additionally checks referential,
numerical and engineering invariants described below.

Each record lists required fields explicitly. An optional field may be
omitted or null. Typed encoding omits absent fields and preserves authored
array order. An optional Boolean with no value is false when used as a
flag. Objects reject unknown fields except within supported namespaced
`extensions` maps. The codec retains their arbitrary JSON values, including
exact decimal numbers. Coordinates in 2D use signed 64-bit integer
nanometres. Readers must preserve integers beyond JavaScript's safe integer
range. 3D transforms use finite binary64 values. Hashes cover exact input
bytes, including whitespace and numeric serialization.

IDs use 1–128 ASCII characters, start with a letter or digit and allow
letters, digits, dot, dash and underscore. They are case-sensitive. Resource
IDs are project-scoped. Engineering IDs are scoped to the containing
document or declaring record indicated by their reference. Title and path
changes retain IDs. Copying a project into a new project identity retains its
local resource IDs and document-scoped IDs. Copying a document into a new
resource identity retains its local objects and external references unless
the caller supplies an explicit transformation.

Existing payload keys, CircuitGraph 1.0–1.2, PCB documents and CAD containers
keep their established contracts. Unsupported versions stay byte-preserving.
Migration requires an independently validated, explicit transition.
The registry accepts owner-supplied transitions to and from the typed keys.

The 1.1 payloads contain the corresponding 1.0 object under `library`,
`schematic`, or `assembly` and additional typed fields beside it. This
retains the exact 1.0 schema and makes new authoritative facts visible only
to a reader of the new schema key. A 1.0 writer must preserve a 1.1 file
as opaque authored content. An explicit 1.0 to 1.1 migration preserves
the envelope resource ID, extensions and all existing payload information.
To reverse it, prove the additional facts can be preserved by the target or
reject the conversion. Neither JSON Envelope nor package profile versions
change when adopting these keys.

## Authored data in 1.1

- Library ports name a logical pin within an exact component revision. Port
  direction, width from 1 to 65,536, and optional signal domain describe
  the authored interface. Direction must agree with explicit input,
  output and bidirectional pin functions. Pins marked no-connect have
  no port. Component controls declare 1–64 bit values for
  persistent switch and source state, including controls driving output
  ports. Controls and electrical ports have separate identities.
- Board contacts have unique IDs within a board revision and positions in
  millimetres in the board frame. An intrinsic node lists its contacts.
  Membership is exclusive across nodes. An ungrouped contact is isolated.
  Board definitions are reusable. The project pins the library revision and
  selects an exact board ID and board revision. Model and insertion assets
  use declared `dependency` edges and SHA-256 locks.
- A physical package selects exactly one existing component revision and
  variant with a footprint. It may reference a native model and declare a
  typed lead section. A mechanical profile selects that package revision and
  a geometry revision. Exits refer to physical terminals, with body-local
  positions and optional normalized direction vectors. Length, clearance,
  and bend metadata use millimetres. Unknown geometry can remain in a pinned
  asset. Loaders do not solve geometry or evaluate derived routes.
- A schematic can assign domains to authored nets and give annotations style
  in integer nanometres and RGB channels from 0 to 255. Memory configuration
  belongs to an instance and named slot. Depth is nonzero and width is
  1–64 bits. Inline words are lowercase hexadecimal strings with no leading
  zero except the value `0`. They appear in ascending address order and
  exactly match depth. An optional pinned asset is an alternate initialization
  source with a caller-selected encoding. Neither source is required to
  describe a configured but unspecified image. An initial port input must
  resolve to a declared single-bit digital, clock, or unspecified-domain
  input or bidirectional port. An initial control word must fit the exact
  declared component control width. These fields describe authored intent.
- The assembly's placed part identifies an exact component and package, with
  an optional precise mechanical profile and geometry revision. Each mounted
  part is a child of its board placement or remains a free placement without
  a mount. Terminal bindings name contacts on that exact board revision.
  Each contact receives at most one mounted part-terminal binding. Rigid
  mounts carry no flexible leads or routing templates. Flexible mounts select
  a mechanical profile and may provide manual board-local control points or
  an automatic routing template token. Each authored lead has an exit in the
  profile, a bound terminal and no more than the declared number of controls.
- A jumper names two authored board/contact endpoints and optional shape
  and visual intent. Its point frame is the named assembly instance, or the
  assembly root world frame when omitted. Units are millimetres. A jumper,
  a mount and intrinsic nodes provide physical associations for a derived
  topology view. They never mutate the schematic's authored nets. A consumer
  may compare the two views and report discrepancies.

See the [CircuitGraph mapping](../../docs/en/architecture/circuitgraph-mapping.md)
for historical units, identities, authority, migration and projections.

## Project context and locks

Standalone decoding checks shape and document-local invariants. In a project
or package, resolve shared references with the manifest graph and exact
recorded digests. A payload names the sub-object and revision. The manifest
edge declares the corresponding project relationship.

| Payload reference | Manifest relationship | Target |
| --- | --- | --- |
| Artwork, datasheet or simulation model | `dependency` | Registered native asset |
| 3D model | `dependency` | Registered native asset or CAD container |
| Library or component | `library` | Registered typed local library |
| Schematic instance | `reference` | Registered typed schematic and instance ID |

Required references must resolve locally. No network access or revision
fallback occurs. Multiple references to one resource must all match its
exact SHA-256. A component also selects its exact library version, component
ID, component revision ID and variant. Version and revision strings are exact
tokens. They are never compared as ranges. An assembly may name a schematic
instance alone. When both associations are present, the component lock must
match that instance. The reference index limits its aggregate retained facts
using `Limits::max_json_nodes`.

Stage coordinated revision changes in one Format Core change set. Existing
resources whose bytes change as part of a multi-resource publication use new
paths. Register those paths under the same IDs in the proposed manifest and
keep the old revisions in the read set. An incompatible file change rejects
before the manifest commit point. A portable package writes all registered
local members and validates the same locks against its integrity inventory.
Working project export holds the cooperative writer lock and rechecks the
streamed member bytes before publication. Filesystems without atomic
multi-file snapshots require external editors to cooperate with project
transactions for isolation.

## Library

A library version gives the namespace a registered set of component
revisions. Component IDs may repeat with different revision IDs. Each
revision defines logical pins and at least one variant. Symbols share units.
A variant binds each pin of each selected symbol unit to a declared logical
pin. A logical pin may occur on several symbol pins. A selected footprint's
pads each map to one physical terminal. Every declared terminal has at least
one pad. A terminal may omit its logical pin for a mechanical connection or
unconnected lead.

Component electrical parameters use the stated base unit and exact decimal
value. `tolerance_ppm` is an optional relative tolerance from 0 to 1,000,000.
An instance override that shares a parameter ID uses the definition's unit.
Assembly models use millimetre origins and mount points. Simulation
descriptors carry a dialect, native asset and optional logical terminal
bindings. Artwork and native geometry are external model references.

## Schematic

A schematic has one root sheet. Each other sheet names its parent. An
instance can place more than one symbol unit, including units placed on
different sheets. Schematic positions use a rightward X axis and an upward
Y axis. Rotation is counterclockwise in 90-degree increments. Mirroring
reflects the symbol's local X coordinate before rotation.

A point can belong to at most one net. Net membership is authoritative.
Several placed symbol pins can refer to one logical pin on an instance.
Their assigned nets must agree. Unassigned aliases are permitted.
The ends of a wire share its sheet and match its declared net or are both
unassigned. Coordinate crossings have no effect. To join segments through
a junction, use the same explicit junction point at the segment ends.
Pin anchor and routing coordinates describe presentation. The referenced
unit and symbol pin determine the connection identity.

A child port can reference a port on its immediate parent sheet. Both
points share the same net membership. Local label names identify one net
per sheet and global label names identify one net across sheets.
Hierarchical labels identify a port and match its name. Text labels do not
create connections. Each bus gives unique member indices and net IDs.
An unbound child port, an unconnected pin and an open endpoint are editing
diagnostics. The netlist groups connected pin instances by lexical net ID
and sorts pins by instance, placement and symbol pin. It conveys authored
connectivity and carries no execution or safety approval.

## Assembly

Assemblies are right-handed in millimetres. Each root placement is relative
to the assembly origin. Transform a column vector by positive local axis
scale, then quaternion rotation, then translation. The quaternion is
`[x, y, z, w]` with squared norm within `1e-9` of one. The projection
normalizes before use. Compose a world transform as parent times local.
The result is an affine matrix and may contain shear under nonuniform
ancestor scaling. A configuration can override local placement or suppress
an instance and its descendants. Validation checks composed transforms for
every configuration with transform overrides. The summed instance counts of
those configurations are limited to 2,000,000.

Two distinct instances and valid local anchors define an attachment pair.
Distance constraints use millimetres. Joint axes are unit vectors in the
source anchor frame. Revolute travel is radians and prismatic travel is
millimetres. Fixed joints have no axis or travel. Constraints and joints
carry authored intent. Geometry evaluation, constraint solving and
simulation require their own engine and evidence.
