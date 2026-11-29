# CircuitGraph 1.0–1.2 and native authored data

The mapping uses the local Contracts source at
`65c6c0c173be3f30c198d0cbb0521dc9bd98ef58`. The relevant schema and validator
paths had no diff from the investigation reference
`1d092e2ab061537d8bdec3ec020ff03e779fe11f`. The frozen October 16
schema, memory and public-wire baselines supply additional compatibility
anchors. This guidance describes conversion requirements for a future
adapter. Native formats remain the writable project representation. Contracts
owns each CircuitGraph version and the future derived exchange contract.

## Graph and topology

The graph source paths below are relative to
`contracts/circuit-schema/{circuit,module,connection,circuit-v1.2}.schema.json`.
The shared graph requires `schema_version`, `circuit_id`, `modules` and
`connections`. The outer document and connection records reject additional
fields. Module records and `properties`/metadata objects retain open data.
Version 1.2 additionally caps modules at 2,000 and connections at 10,000.

| Historical field | Meaning and native authority | Conversion and validation |
| --- | --- | --- |
| `schema_version` (1.0–1.2) | Exchange profile, scoped to the source graph | Dispatch using the exact source version. Preserve the original graph and use independent version tags for native documents. |
| `circuit_id` | Authored circuit identity in the exchange document | Preserve provenance in an extension or exact source asset. Keep it distinct from `.cirproj` project ID, the registered `.cirsch` ID and service document IDs. |
| `modules[].id` | Graph-scoped instance, including parts, boards and visual labels | Map to a document-scoped schematic/assembly/object ID with a stable crosswalk. Dots are reserved in legacy endpoints and colons occur in contact names. Direct use requires native ID conformance. Persist an injective crosswalk for arbitrary Unicode, long IDs and reserved characters, including contact IDs and node IDs. |
| `modules[].type` | Editor catalog alias or unknown owner type | Resolve pinned definitions and variants in `.cirlib` when available. Map boards to reusable board definitions and labels to annotations. Preserve an unknown type and its exact authored bytes. Avoid fallback to a newer catalog entry. |
| `modules[].position.{x,y,z}`, `rotation` (free) | Optional editor world position and yaw in degrees about Y | Transform to a `.cir3d` local translation and quaternion. Preserve missing-axis/rotation provenance or apply the source reader's explicit defaults. Missing positions imply no connectivity. |
| `connections[].source`, `destination` | Directed `module.port` references, case-sensitive | Resolve exact pins through the selected part and port maps. Group electrical equivalence in `.cirsch` nets while preserving directed edge provenance where direction is meaningful. Resolve passive `inout` terminals without fabricating drivers. |
| `metadata`, `modules[].properties` and unknown module fields, `connections[].metadata` | Arbitrary descriptive and presentation data with selected opt-in namespaces | Translate known authored fields and carry remaining values in namespaced native extensions or the exact source. Preserve integer/decimal precision. Many-to-one edge-to-net conversion needs retained metadata if individual edge authorship matters. |

Validate duplicate module identities, dangling modules, finite coordinates and
typed content under the source profile. Editor constraints additionally use
port widths, directions, duplicate edges and driver counts. Native nets,
sheet ports, labels, junctions and buses are authored definitions that can
exceed historical graph expressiveness. A deterministic derived edge list
needs a contract-level rule for port direction, fan-out and representative
edges. Visual crossings and proximity have no electrical meaning.

## Components, signals and memory

Source paths include `contracts/catalog-source/{editor,parts,logic-ic,instruments}`,
`contracts/design-models/signal-domains.schema.json`,
`flexible-mount.schema.json#ComponentDesignPropertiesV1` and
`contracts/memory/memory-image.schema.json`.

| Historical field | Meaning and native authority | Conversion and validation |
| --- | --- | --- |
| Catalog component/part ID, revision, aliases, package and package revision | Reusable component revision, package representation, footprint and terminal mapping in `.cirlib` | Map catalog aliases to explicit IDs and choose the exact revision and variant. A default from a historical descriptor is an adapter input and must match the source reader. |
| Catalog pins/ports `id,direction,width,domain`; module `signal_domains.version,ports.*` | Stable logical pins and optional input/output/inout, bit width and signal classification | Declare reusable ports in the selected `.cirlib` revision. An instance-specific domain that disagrees with a reusable pin declaration needs a scoped variant or preserved override. Net domains can be authored in `.cirsch`; preserve declared domain distinctions and validate names and widths against the source catalog. |
| `properties.resistanceOhms,resistance_ohm,powerWatts,tolerancePercent,capacitanceFarads,voltageRatingVolts,forwardVoltageVolts,leakageCurrentAmps,zenerVoltageVolts,maxCurrentAmps` | Authored electrical quantities in SI units | Use exact-JSON `.cirsch` parameter overrides; convert percent to ppm when representable and retain fractional precision as a separately named ratio parameter when necessary. Respect canonical-over-alias precedence and source-specific ranges. |
| `properties.capacitorType,buzzerType,transistorType,color` | Selected type, polarity or presentation | Map authoritative variant selections in `.cirlib`. Preserve known presentation values in extensions. Source type restrictions remain with the adapter. |
| Input module `properties.state,value` and clock settings | Persistent authoring defaults distinct from stimuli | Declare exact component controls in the library and store hexadecimal initial values in the schematic. Runtime updates, generated test vectors and capture data belong to the consuming execution service. |
| `properties.memory.{version,word_bits,depth,data[]}` | Local authored byte initialization, ascending addresses | Use a named memory slot and losslessly convert each byte to a canonical hexadecimal word, or pin an exact native asset. Check historical width 8, depth 1–256, equal length and range 0–255. New memory slots support widths up to 64 bits. Runtime timing, observed memory and physical RAM capability are external. |
| Catalog device families, executable profiles, simulator/hardware bindings and diagnostics | Owner-specific runtime registration and execution eligibility | Keep authority with Contracts and the runtime owners. A local library can reference an authored model without selecting a hardware route or conferring permission. |

## Boards, placement and mechanics

Source paths include `module.schema.json#mount,point,pinContact`,
`contracts/design-models/flexible-mount{,-v1.1}.schema.json`,
`breadboards.json`, `breadboard-mechanics.schema.json`,
`board-insertion.schema.json`, and `package-shape.schema.json`.

| Historical field | Meaning and native authority | Conversion and validation |
| --- | --- | --- |
| Breadboard profile `id,version,moduleTypes,pitch,deckHeight,contacts[].{contactId,localPosition,nodeId}` | Revisioned canonical authored contact positions and intrinsic node memberships in `.cirlib` | Resolve legacy board aliases through the catalog, normalize lengths, map IDs injectively and group contacts by node. Pitch and deck geometry may be retained as reusable model data. Declared rails do not assert measured topology. |
| Breadboard mechanics `id,version,moduleTypes,insertionDepthMm,cavityDepthMm,floorClearanceMm,mouthHalfWidthWorld,throatHalfWidthWorld,throatDepthMm,insulationClearanceMm`; board insertion `version,mechanicalProfileId,maxExternalLeadMm` | Reusable mating and cavity geometry | Retain in a pinned library-owned insertion/geometry asset with explicit units. Insertion, collision and electrical feasibility require an owner evaluator. |
| Rigid `mount.{kind,version,boardId,partId,partRevision,packageId,packageRevision}` (1.1/1.2) | Board membership plus exact component and package identity | Register a placed board and an assembly child mounting it. Require exact pins and package compatibility. Retain mount schema/version as provenance when required. |
| Rigid `mount.pose.position.{x,y,z},pose.rotation` | Board-local editor world coordinates and degree yaw | Transform to board-local millimetres with the legacy scale. Apply the legacy coordinate frame before projecting the quaternion. Free placement fields are mutually exclusive with legacy mounts. |
| `mount.contacts[].{kind,version,pinId,contactId}` | Exact physical terminal insertion correspondence | Map to `.cir3d` terminal/contact bindings for the selected board and package. Legacy mounts require every package pin exactly once. A partial native design needs completion before strict reverse projection. Legacy rigid validation also checks board fit, gap and geometric alignment. |
| Flexible `mount.{kind,version,boardId,partId,partRevision,packageId,packageRevision,mechanicalProfileId,mechanicalProfileRevision,geometryRevision}` (1.2) | Exact instance, board, physical representation and reusable mechanics | Select a pinned component, package, mechanical profile and geometry revision. Rigid/flexible are independent from legacy wire version numbers. |
| Flexible `mount.bodyPose.{position,rotation}.{x,y,z}` | Body center on board and editor Euler angles | Convert translation with the documented scale and compose fixed Euler **YXZ** (`Ry × Rx × Rz`) in the source frame. Preserve sufficient source precision or report conversion loss. |
| Flexible `mount.leads[].{pinId,controlPoints[]}`; `mount.routing.{version,mode,template}` | Authored board-local control points or automatic route template with derived leads | Store manual control points in `.cir3d` or store the template intent. Treat saved template-derived geometry as provenance if that owner requires parity. Validate declared exits and limits. Solving bends, checking lead length and clearance, and interpreting specific templates remain adapter/engine responsibilities. |
| Free `physicalDescriptor.{version,partId,partRevision,packageId,packageRevision}` (1.2) | Explicit detached physical representation | Keep a pinned part/package even without a mount. Preserve the source distinction between explicit historical selection and a reader's implicit fallback. |
| Mechanical profile `id,revision,packageId,packageRevision,strategy,bodyOrigin,pins[].{pinId,bodyExitMm},minLeadLengthMm,maxLeadLengthMm,contactStubMm,exitStraightMm,minBendRadiusMm,bodyClearanceMm,maxBodyLiftMm,maxControlsPerLead,preferredBendRadiusMm` | Generic reusable mechanics in `.cirlib` | Map dimensions and exits explicitly. Capture strategy/origin and source-specific dimensions via a versioned asset or extension where the generic mechanics has no equivalent. |
| Package shape `version,family,embeddedDepthMm,leadSection.{kind,widthMm,thicknessMm,shoulderWidthMm},leadExits[].{pinId,positionMm,normal}` and family dimensions | Typed cross-section and exits, with owner-specific geometry | Use generic terminal/section/exit fields and retain the shape parameters as a revision-locked native geometry asset. Lens, flange, case, button, cover, rivet, sheet, base, knob, slot, actuator, digit, opening, recess and shoulder-specific dimensions remain geometry data. No procedural conversion is required for byte retention. |

The standard board specification uses 0.13 editor world units per 2.54 mm.
The adapter must select the appropriate source board frame and unit convention
for each historical file. Preserve coordinate basis, origin and handedness.
For a handedness/basis change (B), convert rotation by (B R B^{-1}) and
translation through the same basis and scale. Legacy screen-up conventions,
frame placement and missing fields require source-specific decisions.

## Presentation and public API boundaries

| Historical field | Native destination | Conversion and ownership |
| --- | --- | --- |
| `metadata.wireVisual.{version,color,routeMode,controlPoints[].{space,moduleId,position.{x,y,z}},thickness,height,layer,frameModuleId}` | `.cir3d` jumper geometry or `.cirsch` wire presentation | Apply the coordinate transform per point and optional frame. Map RGB and route intent, preserve unknown visual fields and avoid treating display thickness as a physical conductor diameter without an explicit conversion rule. A logical edge without physical contact endpoints remains a schematic wire with retained presentation metadata. |
| Lead visual `leadForm,leadLengthMm,bodyLiftMm` | `.cir3d` placement intent and optional source extension | Preserve without interpreting a paint-only lead as a physical contact. Owner shape validators retain their versioned rules. |
| Label `properties.{version,text,fontSizeMm,textColor,backgroundColor,paddingMm,boardId}` | `.cirsch` annotations and styles; board-local placement or association in `.cir3d` | Convert compatible styling to RGB and nanometres. Retain alpha/color variants or board-relative display semantics where no direct native representation exists. Labels are visual-only in the legacy graph and do not create valid connection endpoints. |
| Public placement 2.0 `graph,graph_schema_version,document_id,project_id,owner_id,name,revision,base_revision,created_at,updated_at,items,next_cursor` | Derived transport representation and service record | Project IDs and resource metadata may map where an authorized service explicitly decides. Service revisions, ownership, timestamps and pagination keep their service meaning. |
| Public experiment/simulation `station_id,experiment_id,snapshot_id,source,execution_mode,assignment_id,circuit_document_id,circuit_revision,clock_config,generator_config,capture_config,test_vectors` | External runtime and application domains | Validate at the owner boundary. Native project data can be used as an input, with no implied station authorization, observed contact, capture result or execution permission. |

Public placement records use the version 2.0 API discriminator independently
of the graph. `CircuitSummaryV2` carries service record fields.
`CircuitDocumentV2` adds `graph`. `CircuitPageV2` carries up to 100
summaries and a nullable cursor. `CircuitCreateV2` uses `name,graph` and
`CircuitSaveV2` adds `base_revision`, an optimistic service revision.
`ExperimentDocumentReferenceV2.circuit_id` is the circuit in the execution
reference. Only a `SAVED_DOCUMENT` source carries `document_id,revision`.
`ASSIGNMENT_CONTEXT` uses a null `graph_schema_version`. Other sources
carry an exact supported graph key. `ExperimentCreateV2.circuit_graph` is
mutually exclusive with the paired `circuit_document_id,circuit_revision`.
`SimulationRequestV2.inputs` is runtime stimulus. Preserve these record
semantics at the service boundary.

In the legacy visual schema, a module-space point requires `moduleId`.
Coordinate objects retain unknown display fields. Thickness must be
positive, height and layer nonnegative, and color is a six-digit RGB token.
Lead visuals distinguish straight, formed and offset forms and bound
lead length and body lift. These constraints apply when emitting the source
profiles.

## Adapter inputs and open decisions

Use `EngineeringDocument::decode`, the schematic `netlist`, board
`contact_nodes`, assembly `world_transforms` and `EngineeringIndex` to load
authored records and verify the same content revisions. Retain original
CircuitGraph bytes through legacy transport. Every conversion needs the exact
source catalog, identity mapping, coordinate convention, logical projection
rules and an explicit disposition for unsupported fields. A future adapter
must decide how to represent multi-sheet buses, undirected/passive
connectivity, high-precision numbers, temporal inputs, legacy geometry
evaluation and partially resolved placements. File integrity and authored
reference checks carry no solver or execution acceptance.
