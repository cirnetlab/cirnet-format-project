#![cfg(feature = "package")]

use cirnet_format_project::{
    Digest, Error,
    cad::{
        self, BlobRef, BlobSource, CacheIdentity, CacheKind, CacheSource, CadDesign, CadLimits,
        CadReader, CadSchema,
    },
};
use std::io::{Cursor, Read, Write};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const DOCUMENT: &[u8] = br#"{
  "format": 104,
  "features": [{"id":"stable-parent","kind":"sketch","constraints":[{"distance":0.12345678901234567890123456789}]}],
  "future": {"enabled":true}
}"#;
const GEOMETRY: &[u8] = b"CAD fixture\0\xff\x17";

fn reference() -> BlobRef {
    BlobRef {
        sha256: Digest::of(GEOMETRY),
        encoding: "brep-v1".into(),
        bytes: GEOMETRY.len() as u64,
    }
}

fn identity() -> CacheIdentity {
    CacheIdentity {
        format: "test-model".into(),
        version: "1".into(),
        producer: "test-cad".into(),
        producer_version: "3".into(),
        encoding: "test-native".into(),
        encoding_version: "2".into(),
        kernel: "test-kernel/4".into(),
        evaluation_source: "test-build/x86-64".into(),
        evaluation_inputs: Digest::of(b"tolerance=1e-7"),
    }
}

fn sample(limits: &CadLimits) -> Vec<u8> {
    let mut first = GEOMETRY;
    let mut duplicate = GEOMETRY;
    let mut preview = &b"derived"[..];
    let mut other_encoding = GEOMETRY;
    let mut other_reference = reference();
    other_reference.encoding = "geometry-v1".into();
    cad::write(
        Cursor::new(Vec::new()),
        CadDesign {
            schema: &CadSchema {
                format: "example.upstream".into(),
                version: "104".into(),
            },
            document: DOCUMENT,
            blobs: &mut [
                BlobSource {
                    reference: other_reference,
                    bytes: &mut other_encoding,
                },
                BlobSource {
                    reference: reference(),
                    bytes: &mut first,
                },
                BlobSource {
                    reference: reference(),
                    bytes: &mut duplicate,
                },
            ],
            caches: &mut [CacheSource {
                kind: CacheKind::Model,
                identity: identity(),
                sha256: Digest::of(preview),
                length: preview.len() as u64,
                bytes: &mut preview,
            }],
        },
        limits,
    )
    .unwrap()
    .into_inner()
}

fn repack(
    bytes: &[u8],
    mut replace: impl FnMut(&str, &mut Vec<u8>) -> bool,
    extra: Option<(&str, &[u8])>,
) -> Vec<u8> {
    let mut original = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for index in 0..original.len() {
        let mut file = original.by_index(index).unwrap();
        let name = file.name().unwrap().into_owned();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if replace(&name, &mut data) {
            output.start_file(name, options).unwrap();
            output.write_all(&data).unwrap();
        }
    }
    if let Some((name, data)) = extra {
        output.start_file(name, options).unwrap();
        output.write_all(data).unwrap();
    }
    output.finish().unwrap().into_inner()
}

#[test]
fn deterministic_exact_design_and_binary_round_trip() {
    let limits = CadLimits::default();
    let bytes = sample(&limits);
    assert_eq!(bytes, sample(&limits));
    let mut reader = CadReader::open(Cursor::new(bytes.as_slice()), &limits).unwrap();
    let metadata = reader.inspect().metadata.as_ref().unwrap();
    assert_eq!(metadata.schema.version, "104");
    assert_eq!(metadata.required_blobs.len(), 2);
    assert_eq!(reader.document_bytes(), Some(DOCUMENT));
    assert!(reader.read_cache(CacheKind::Model, &identity()).is_none());
    reader.verify_required().unwrap();
    let mut binary = Vec::new();
    reader.copy_blob(&reference(), &mut binary).unwrap();
    assert_eq!(binary, GEOMETRY);
    assert_eq!(
        reader.read_cache(CacheKind::Model, &identity()).as_deref(),
        Some(&b"derived"[..])
    );
    let mut different = identity();
    different.evaluation_inputs = Digest::of(b"other evaluation inputs");
    assert!(reader.read_cache(CacheKind::Model, &different).is_none());
    let mut exact = Vec::new();
    let (size, digest) = reader.copy_original(&mut exact).unwrap();
    assert_eq!(size, bytes.len() as u64);
    assert_eq!(digest, Digest::of(&bytes));
    assert_eq!(exact, bytes);
}

#[test]
fn missing_and_wrong_required_payloads_block_adoption() {
    let limits = CadLimits::default();
    let bytes = sample(&limits);
    let missing = repack(&bytes, |name, _| !name.ends_with(".brep-v1"), None);
    assert!(matches!(
        CadReader::open(Cursor::new(missing), &limits),
        Err(Error::Missing(_))
    ));
    let corrupt = repack(
        &bytes,
        |name, data| {
            if name.ends_with(".brep-v1") {
                data[2] ^= 0xff;
            }
            true
        },
        None,
    );
    let mut reader = CadReader::open(Cursor::new(corrupt), &limits).unwrap();
    assert!(matches!(reader.verify_required(), Err(Error::Integrity(_))));
}

#[test]
fn optional_damage_and_oversize_are_cache_misses() {
    let limits = CadLimits::default();
    let bytes = sample(&limits);
    let corrupt = repack(
        &bytes,
        |name, data| {
            if name == "cache/bodies.bin" {
                data[0] ^= 0xff;
            }
            true
        },
        None,
    );
    let mut reader = CadReader::open(Cursor::new(corrupt), &limits).unwrap();
    reader.verify_required().unwrap();
    assert!(reader.read_cache(CacheKind::Model, &identity()).is_none());
    let undersized = CadLimits {
        max_cache_bytes: 1,
        ..limits
    };
    let mut reader = CadReader::open(Cursor::new(bytes), &undersized).unwrap();
    reader.verify_required().unwrap();
    assert!(reader.read_cache(CacheKind::Model, &identity()).is_none());
}

#[test]
fn unknown_members_and_versions_transport_without_rewriting() {
    let limits = CadLimits::default();
    let bytes = sample(&limits);
    let extra = repack(
        &bytes,
        |_, _| true,
        Some(("extensions/owner.bin", b"owner extension")),
    );
    let mut reader = CadReader::open(Cursor::new(extra.as_slice()), &limits).unwrap();
    assert!(reader.inspect().preservation_only);
    assert_eq!(
        reader.inspect().unknown_members[0].as_str(),
        "extensions/owner.bin"
    );
    reader.verify_for_transfer().unwrap();
    let mut exact = Vec::new();
    reader.copy_original(&mut exact).unwrap();
    assert_eq!(exact, extra);

    let future = repack(
        &bytes,
        |name, data| {
            if name == "container.json" {
                *data = br#"{"format":"cirnet.cad-container","format_version":"90.0","future_schema":{}}"#.to_vec();
            }
            true
        },
        None,
    );
    let mut reader = CadReader::open(Cursor::new(future), &limits).unwrap();
    assert!(reader.inspect().preservation_only);
    assert_eq!(reader.inspect().container_version, "90.0");
    assert!(reader.inspect().metadata.is_none());
    assert!(matches!(
        reader.verify_required(),
        Err(Error::Unsupported { .. })
    ));
    reader.verify_for_transfer().unwrap();
}

#[test]
fn enforces_path_and_archive_wide_limits() {
    let limits = CadLimits::default();
    let bytes = sample(&limits);
    let unsafe_name = repack(&bytes, |_, _| true, Some(("../owner.bin", b"unsafe")));
    assert!(matches!(
        CadReader::open(Cursor::new(unsafe_name), &limits),
        Err(Error::Path(_))
    ));
    let alias = repack(
        &bytes,
        |_, _| true,
        Some(("DOCUMENT.JSON", b"unsafe alias")),
    );
    assert!(matches!(
        CadReader::open(Cursor::new(alias), &limits),
        Err(Error::Conflict(_))
    ));
    let tight = CadLimits {
        max_expanded_bytes: 1,
        ..limits
    };
    assert!(matches!(
        CadReader::open(Cursor::new(bytes), &tight),
        Err(Error::Limit { .. })
    ));
}

#[test]
fn cancellation_interrupts_metadata_and_required_verification() {
    let limits = CadLimits::default();
    let bytes = sample(&limits);
    assert!(matches!(
        CadReader::open_with(Cursor::new(bytes.as_slice()), &limits, || Err(
            Error::Cancelled
        )),
        Err(Error::Cancelled)
    ));
    let mut reader = CadReader::open(Cursor::new(bytes.as_slice()), &limits).unwrap();
    let mut calls = Vec::new();
    assert!(matches!(
        reader.verify_for_transfer_with(|count| {
            calls.push(count);
            if count > 0 {
                Err(Error::Cancelled)
            } else {
                Ok(())
            }
        }),
        Err(Error::Cancelled)
    ));
    assert_eq!(calls, [0, GEOMETRY.len() as u64]);
    assert!(reader.read_cache(CacheKind::Model, &identity()).is_none());
    assert!(reader.verify_for_transfer().is_ok());
}

#[test]
fn owner_design_preserves_decimal_tokens_beyond_binary64_range() {
    let limits = CadLimits::default();
    let document = br#"{"extent":1.00000000000000000000000001e400,"scale":1e-400,"future":{"index":123456789012345678901234567890}}"#;
    let bytes = cad::write(
        Cursor::new(Vec::new()),
        CadDesign {
            schema: &CadSchema {
                format: "example.high-precision".into(),
                version: "1".into(),
            },
            document,
            blobs: &mut [],
            caches: &mut [],
        },
        &limits,
    )
    .unwrap();
    let reader = CadReader::open(bytes, &limits).unwrap();
    assert_eq!(reader.document_bytes(), Some(document.as_slice()));
}

#[test]
fn metadata_inspection_defers_large_required_payload_and_verification_streams() {
    use std::{
        cell::Cell,
        io::{Seek, SeekFrom},
        rc::Rc,
    };

    struct Meter<R> {
        inner: R,
        delivered: Rc<Cell<u64>>,
    }

    impl<R: Read> Read for Meter<R> {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            let count = self.inner.read(bytes)?;
            self.delivered.set(self.delivered.get() + count as u64);
            Ok(count)
        }
    }

    impl<R: Seek> Seek for Meter<R> {
        fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(position)
        }
    }

    const BLOB_BYTES: u64 = 12 * 1024 * 1024;
    let (length, sha256) =
        cirnet_format_project::hash_reader(std::io::repeat(0x9b).take(BLOB_BYTES), BLOB_BYTES)
            .unwrap();
    let mut payload = std::io::repeat(0x9b).take(BLOB_BYTES);
    let limits = CadLimits::default();
    let file = cad::write(
        tempfile::tempfile().unwrap(),
        CadDesign {
            schema: &CadSchema {
                format: "example.streaming".into(),
                version: "1".into(),
            },
            document: DOCUMENT,
            blobs: &mut [BlobSource {
                reference: BlobRef {
                    sha256,
                    encoding: "brep-v1".into(),
                    bytes: length,
                },
                bytes: &mut payload,
            }],
            caches: &mut [],
        },
        &limits,
    )
    .unwrap();
    let delivered = Rc::new(Cell::new(0));
    let mut reader = CadReader::open(
        Meter {
            inner: file,
            delivered: delivered.clone(),
        },
        &limits,
    )
    .unwrap();
    let metadata_read = delivered.get();
    assert!(metadata_read < 512 * 1024);
    reader.verify_required().unwrap();
    assert_eq!(delivered.get() - metadata_read, BLOB_BYTES);
}
