//! Throughput of reading one header-heavy file held in memory.
#![allow(clippy::restriction, clippy::pedantic, missing_docs)] // the strict lints are for library code

#[path = "../tests/common/mod.rs"]
mod common;

use arrow_dicom::parse::Parser;
use arrow_dicom::{ReadOptions, read_bytes};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use std::hint::black_box;

fn read(c: &mut Criterion) {
    // An enhanced multi-frame style header: one sequence with 1000 items.
    let items: Vec<u8> = (0..1000)
        .flat_map(|i: u32| {
            common::item(&common::explicit(0x0008_1155, "UI", format!("1.2.{:04}", i).as_bytes()))
        })
        .collect();
    let body =
        [common::explicit(0x0008_1140, "SQ", &items), common::explicit(0x0010_0010, "PN", b"A^B ")]
            .concat();
    let data = common::file(common::EXPLICIT_LE, &body);

    let mut group = c.benchmark_group("read");
    group.throughput(Throughput::Bytes(data.len() as u64));
    group.bench_function("parse", |b| b.iter(|| Parser::new(black_box(&data)).unwrap().count()));
    group.bench_function("to_arrow", |b| {
        b.iter(|| read_bytes("bench", black_box(&data), ReadOptions::default()).unwrap())
    });
    group.bench_function("to_arrow_tolerant", |b| {
        let options = ReadOptions::default().with_tolerant(true);
        b.iter(|| read_bytes("bench", black_box(&data), options).unwrap())
    });
    group.finish();
}

criterion_group!(benches, read);
criterion_main!(benches);
