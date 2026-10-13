use super::*;
use rtkampi::{Format, Op as AOp, Record, Section as AmpSection};

/// Golden file for [`tiny`]; the kernel parser tests can reuse these bytes.
const GOLDEN: [u8; 128] = [
    0x52, 0x54, 0x41, 0x4d, 0x01, 0x00, 0x20, 0x00, 0x80, 0x00, 0x00, 0x00, 0xb8, 0x9e, 0x08, 0xae,
    0x1e, 0x13, 0x62, 0x14, 0x16, 0x13, 0x04, 0x01, 0x01, 0x10, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x10, 0x00,
    0x01, 0xc0, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x01, 0x00, 0x10, 0x00, 0x9c, 0xc0, 0x00, 0x00, 0x71, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x19, 0x00, 0x37, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x19, 0x00, 0x37, 0x00,
];

fn tiny() -> Tuning {
    Tuning {
        codec_ssid: 0x1462_131e,
        amp_type: 0x1316,
        addr_bytes: 4,
        data_bytes: 1,
        slaves7: vec![0x10],
        sections: vec![
            Section::Event {
                event: Event::INIT,
                ops: vec![
                    Op::Write {
                        slave7: 0x10,
                        reg: 0xc001,
                        val: 0x14,
                    },
                    Op::DelayMs(10),
                ],
            },
            Section::Event {
                event: Event::POWERON,
                ops: vec![Op::Write {
                    slave7: 0x10,
                    reg: 0xc09c,
                    val: 0x71,
                }],
            },
            Section::R0Limits(vec![(0, 0x19, 0x37), (1, 0x19, 0x37)]),
        ],
    }
}

/// Re-seals a hand-edited file: fixes `total_len` and the CRC.
fn seal(mut b: Vec<u8>) -> Vec<u8> {
    let n = u32::try_from(b.len()).expect("small");
    b[8..12].copy_from_slice(&n.to_le_bytes());
    b[12..16].fill(0);
    let c = crc32(&b);
    b[12..16].copy_from_slice(&c.to_le_bytes());
    b
}

#[test]
fn crc32_check_value() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn golden_bytes() {
    assert_eq!(tiny().encode().expect("encode"), GOLDEN);
    assert_eq!(Tuning::parse(&GOLDEN).expect("parse"), tiny());
}

#[test]
fn round_trip_with_biquad() {
    let mut t = tiny();
    t.slaves7 = vec![0x10, 0x11];
    t.sections.push(Section::Biquad(vec![
        Op::Write {
            slave7: 0x11,
            reg: 0xc200,
            val: 0x7f,
        },
        Op::DelayMs(100),
    ]));
    let bytes = t.encode().expect("encode");
    assert_eq!(Tuning::parse(&bytes).expect("parse"), t);
}

#[test]
fn bad_magic_version_header_len() {
    let mut b = GOLDEN.to_vec();
    b[0] = b'X';
    assert!(matches!(Tuning::parse(&seal(b)), Err(Error::BadMagic(_))));
    let mut b = GOLDEN.to_vec();
    b[4] = 2;
    assert_eq!(Tuning::parse(&seal(b)), Err(Error::BadVersion(2)));
    let mut b = GOLDEN.to_vec();
    b[6] = 36;
    assert_eq!(Tuning::parse(&seal(b)), Err(Error::BadHeaderLen(36)));
}

#[test]
fn bad_crc_and_length() {
    let mut b = GOLDEN.to_vec();
    b[100] ^= 1;
    assert!(matches!(Tuning::parse(&b), Err(Error::BadCrc { .. })));
    let mut b = GOLDEN.to_vec();
    b.push(0);
    assert!(matches!(Tuning::parse(&b), Err(Error::BadLength { .. })));
    assert!(matches!(
        Tuning::parse(&GOLDEN[..127]),
        Err(Error::BadLength { .. })
    ));
    assert!(matches!(
        Tuning::parse(&GOLDEN[..10]),
        Err(Error::Truncated { .. })
    ));
    let mut b = GOLDEN.to_vec();
    b.push(0);
    assert_eq!(Tuning::parse(&seal(b)), Err(Error::Trailing(1)));
}

#[test]
fn too_many_items() {
    let mut t = tiny();
    t.sections = vec![Section::Biquad(vec![Op::DelayMs(1); MAX_ITEMS + 1])];
    assert!(matches!(t.encode(), Err(Error::TooManyItems { .. })));
    // The parser rejects the count in a hand-made header too.
    let mut b = GOLDEN.to_vec();
    b[32 + 10..32 + 12].copy_from_slice(&1025u16.to_le_bytes());
    assert!(matches!(
        Tuning::parse(&seal(b)),
        Err(Error::TooManyItems {
            section: 0,
            items: 1025
        })
    ));
    let mut t = tiny();
    t.sections = vec![Section::Biquad(Vec::new()); MAX_SECTIONS + 1];
    assert!(matches!(t.encode(), Err(Error::TooManySections(65))));
}

#[test]
fn too_large() {
    let mut t = tiny();
    let write = Op::Write {
        slave7: 0x10,
        reg: 0xc001,
        val: 0,
    };
    t.sections = vec![Section::Biquad(vec![write; MAX_ITEMS]); 6];
    assert!(matches!(t.encode(), Err(Error::TooLarge(_))));
}

#[test]
fn unknown_op_and_kind() {
    // First item of section 0 is at offset 32 + 12.
    let mut b = GOLDEN.to_vec();
    b[44] = 9;
    assert_eq!(
        Tuning::parse(&seal(b)),
        Err(Error::UnknownOp {
            section: 0,
            item: 0,
            op: 9
        })
    );
    let mut b = GOLDEN.to_vec();
    b[44] = OP_LIMIT; // LIMIT inside an EVENT section
    assert!(matches!(
        Tuning::parse(&seal(b)),
        Err(Error::UnknownOp { .. })
    ));
    let mut b = GOLDEN.to_vec();
    b[32] = 7;
    assert_eq!(
        Tuning::parse(&seal(b)),
        Err(Error::UnknownKind {
            section: 0,
            kind: 7
        })
    );
}

#[test]
fn delay_limit() {
    let mut t = tiny();
    t.sections = vec![Section::Biquad(vec![Op::DelayMs(101)])];
    assert!(matches!(t.encode(), Err(Error::DelayTooLong { .. })));
    // Second item of section 0 is the delay: reg at 32 + 12 + 12 + 4.
    let mut b = GOLDEN.to_vec();
    b[60] = 101;
    assert!(matches!(
        Tuning::parse(&seal(b)),
        Err(Error::DelayTooLong { ms: 101, .. })
    ));
}

#[test]
fn section_delay_limit() {
    let mut t = tiny();
    t.sections = vec![Section::Biquad(vec![Op::DelayMs(100); 5])];
    assert!(t.encode().is_ok());
    t.sections = vec![Section::Biquad(vec![Op::DelayMs(100); 6])];
    assert!(matches!(
        t.encode(),
        Err(Error::SectionDelayTooLong {
            section: 0,
            ms: 600
        })
    ));
}

#[test]
fn reserved_fields_must_be_zero() {
    for (off, name) in [
        (29, "header.reserved"),
        (34, "section.reserved"),
        (40, "section.reserved2"),
    ] {
        let mut b = GOLDEN.to_vec();
        b[off] = 1;
        assert_eq!(
            Tuning::parse(&seal(b)),
            Err(Error::ReservedNonZero(name)),
            "offset {off}"
        );
    }
    let mut b = GOLDEN.to_vec();
    b[45] = 1; // item flags
    assert!(matches!(
        Tuning::parse(&seal(b)),
        Err(Error::BadItem { .. })
    ));
    let mut b = GOLDEN.to_vec();
    b[26] = 1; // unused slave byte
    assert!(matches!(Tuning::parse(&seal(b)), Err(Error::BadSlaves(_))));
}

#[test]
fn width_and_slave_checks() {
    let mut t = tiny();
    t.sections = vec![Section::Biquad(vec![Op::Write {
        slave7: 0x10,
        reg: 1,
        val: 0x100,
    }])];
    assert!(matches!(
        t.encode(),
        Err(Error::Overflow { what: "val", .. })
    ));
    t.sections = vec![Section::Biquad(vec![Op::Write {
        slave7: 0x12,
        reg: 1,
        val: 1,
    }])];
    assert!(matches!(t.encode(), Err(Error::UnknownSlave { .. })));
    let mut t = tiny();
    t.slaves7 = Vec::new();
    assert!(matches!(t.encode(), Err(Error::BadSlaves(_))));
}

fn rec(kind: OpKind, reg: u32, val: u32) -> Record {
    Record {
        op: AOp { kind, reg, val },
        cond: 0,
    }
}

fn synth(sections: Vec<(Event, Vec<Record>)>) -> Script {
    Script {
        format: Format::Modern,
        vendor: 0x10ec,
        amp_type: 0x1316,
        variant: 0,
        amp_count: 2,
        slaves: vec![0x20, 0x22],
        sections: sections
            .into_iter()
            .map(|(event, records)| AmpSection {
                event,
                tag: *b"TEST",
                flags: 0,
                dir_flags: 0,
                slave8: None,
                records,
            })
            .collect(),
    }
}

#[test]
fn from_script_synthetic() {
    let s = synth(vec![
        (
            Event::INIT,
            vec![rec(OpKind::Write, 0xc001, 0x14), rec(OpKind::DelayMs, 5, 0)],
        ),
        (Event::PLAY, vec![rec(OpKind::Write, 1, 1)]),
        (
            Event::AMP_EXTRAINFO,
            vec![rec(OpKind::R0Limits, 0x3719_3719, 0)],
        ),
    ]);
    let (t, warn) = Tuning::from_script(&s, 0x1462_131e, &DEFAULT_EVENTS, false).expect("ok");
    assert!(warn.is_empty());
    assert_eq!((t.addr_bytes, t.data_bytes), (4, 1));
    assert_eq!(t.slaves7, [0x10, 0x11]);
    assert_eq!(
        t.sections,
        [
            Section::Event {
                event: Event::INIT,
                ops: vec![
                    Op::Write {
                        slave7: 0x10,
                        reg: 0xc001,
                        val: 0x14
                    },
                    Op::Write {
                        slave7: 0x11,
                        reg: 0xc001,
                        val: 0x14
                    },
                    Op::DelayMs(5),
                ],
            },
            Section::R0Limits(vec![(0, 0x19, 0x37), (1, 0x19, 0x37)]),
        ]
    );
    let bytes = t.encode().expect("encode");
    assert_eq!(Tuning::parse(&bytes).expect("parse"), t);
}

#[test]
fn from_script_unsupported_and_unknown_chip() {
    let mut s = synth(vec![(
        Event::INIT,
        vec![rec(OpKind::Write, 1, 2), rec(OpKind::ReadOcp, 1, 2)],
    )]);
    let err = Tuning::from_script(&s, 1, &[Event::INIT], false).expect_err("unsupported");
    assert!(
        err.to_string().contains("INIT") && err.to_string().contains("OCP"),
        "{err}"
    );
    let (t, warn) = Tuning::from_script(&s, 1, &[Event::INIT], true).expect("skipped");
    assert_eq!(warn.len(), 1);
    assert_eq!(
        t.sections
            .iter()
            .map(|s| matches!(s, Section::Event { ops, .. } if ops.len() == 2))
            .count(),
        1
    );
    s.amp_type = 0x9999;
    assert_eq!(
        Tuning::from_script(&s, 1, &[Event::INIT], false),
        Err(Error::UnknownChip(0x9999))
    );
}

/// MS-16V5 against the real DAT; run with `RTAIODAT=... cargo test -- --ignored`.
#[test]
#[ignore = "needs the real RTAIODAT.DAT via env RTAIODAT"]
fn real_ms16v5() {
    use rtaiodat::{Database, SectionKind};
    let path = std::env::var("RTAIODAT").expect("RTAIODAT set");
    let data = std::fs::read(path).expect("read DAT");
    let db = Database::parse(&data).expect("parse DAT");
    let script = db
        .blobs_for_ssid(0x1462_131e)
        .flat_map(|b| db.sections(b).collect::<Vec<_>>())
        .find(|s| s.kind().0 == SectionKind::AmpScript)
        .map(|s| Script::parse(s.payload).expect("script"))
        .expect("MS-16V5 amp script");
    let (t, warn) =
        Tuning::from_script(&script, 0x1462_131e, &DEFAULT_EVENTS, true).expect("tuning");
    assert!(warn.len() < 100, "{warn:?}");
    let ops = |ev: Event| {
        t.sections.iter().find_map(|s| match s {
            Section::Event { event, ops } if *event == ev => Some(ops.clone()),
            _ => None,
        })
    };
    let init = ops(Event::INIT).expect("INIT");
    assert_eq!(
        init.iter()
            .filter(|o| matches!(o, Op::Write { .. }))
            .count(),
        39
    );
    assert!(
        init.iter()
            .all(|o| matches!(o, Op::Write { slave7: 0x10, .. } | Op::DelayMs(_)))
    );
    assert_eq!(
        ops(Event::POWERON),
        Some(vec![Op::Write {
            slave7: 0x10,
            reg: 0xc09c,
            val: 0x71
        }])
    );
    assert_eq!(
        ops(Event::POWEROFF),
        Some(vec![Op::Write {
            slave7: 0x10,
            reg: 0xc09c,
            val: 0x70
        }])
    );
    let has = |ev, reg, val| {
        ops(ev).is_some_and(|o| {
            o.contains(&Op::Write {
                slave7: 0x10,
                reg,
                val,
            })
        })
    };
    assert!(has(Event::BASIC_MODE, 0xc012, 0xef));
    assert!(has(Event::ADVANCE_MODE, 0xc012, 0xf7));
    assert!(
        t.sections
            .contains(&Section::R0Limits(vec![(0, 0x19, 0x37), (1, 0x19, 0x37)]))
    );
    let bytes = t.encode().expect("encode");
    assert_eq!(Tuning::parse(&bytes).expect("parse"), t);
}
