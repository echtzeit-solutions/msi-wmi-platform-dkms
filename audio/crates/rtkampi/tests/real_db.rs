//! Tests against a local, proprietary `RTAIODAT.DAT` (path in env `RTAIODAT`; one test
//! needs a newer database from a later driver package in `RTAIODAT_NEW`).
//! Run with `cargo test -p rtkampi -- --ignored`.

use std::collections::{BTreeMap, BTreeSet};

use rtkampi::{BusOp, Event, Format, Op, OpKind, Script, Section};

fn load() -> Vec<u8> {
    let path = std::env::var("RTAIODAT").unwrap_or_else(|_| panic!("set RTAIODAT"));
    std::fs::read(path).unwrap_or_else(|e| panic!("read: {e}"))
}

fn sec(s: &Script, ev: Event) -> &Section {
    s.section(ev).unwrap_or_else(|| panic!("no section {ev}"))
}

fn writes(s: &Section) -> Vec<(u32, u32)> {
    s.records
        .iter()
        .filter_map(|r| match r.op {
            Op {
                kind: OpKind::Write,
                reg,
                val,
            } => Some((reg, val)),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "needs local RTAIODAT.DAT"]
fn msi_131e() {
    let data = load();
    let db = rtaiodat::Database::parse(&data).unwrap_or_else(|e| panic!("{e}"));
    let blob = db
        .blobs_for_ssid(0x1462_131e)
        .find(|b| b.name == "MSI_131E")
        .unwrap_or_else(|| panic!("blob"));
    let payload = db
        .sections(blob)
        .find(|s| s.tag == "RTKAMPI")
        .unwrap_or_else(|| panic!("no RTKAMPI"))
        .payload;
    let s = Script::parse(payload).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.amp_type, 0x1316);
    assert_eq!(s.slaves, [0x20]);
    assert_eq!(s.sections.len(), 8);

    let init = sec(&s, Event::INIT);
    let w = writes(init);
    assert_eq!(w.len(), 39);
    assert_eq!(w[0], (0x0000, 0x01));
    assert_eq!(w[1], (0xc001, 0x14));
    assert_eq!(w.last(), Some(&(0xc09c, 0x71)));
    assert_eq!(
        init.records.last().map(|r| r.op),
        Some(Op {
            kind: OpKind::Write,
            reg: 0xc09c,
            val: 0x71
        })
    );

    assert_eq!(writes(sec(&s, Event::POWERON)), [(0xc09c, 0x71)]);
    assert_eq!(sec(&s, Event::POWERON).records.len(), 1);
    assert_eq!(writes(sec(&s, Event::POWEROFF)), [(0xc09c, 0x70)]);
    let prot = sec(&s, Event::PROTECTION_ON);
    assert_eq!(writes(prot), [(0xc00b, 0xbf), (0xc60e, 0x05)]);
    assert_eq!(prot.records.len(), 2);
    assert!(writes(sec(&s, Event::BASIC_MODE)).contains(&(0xc012, 0xef)));
    assert!(writes(sec(&s, Event::ADVANCE_MODE)).contains(&(0xc012, 0xf7)));
    let events = [
        Event::INIT,
        Event::POWERON,
        Event::PROTECTION_ON,
        Event::BASIC_MODE,
        Event::ADVANCE_MODE,
    ];
    let regs = s.writes(&events);
    assert!(regs.len() >= 39, "{}", regs.len());
    assert!(regs.iter().all(|r| r.slave7 == 0x10));
    let pwr = regs
        .iter()
        .find(|r| r.addr == 0xc09c)
        .unwrap_or_else(|| panic!("no 0xc09c"));
    assert_eq!(pwr.targets, [(Event::INIT, 0x71), (Event::POWERON, 0x71)]);
    assert_eq!(s.first_write(Event::BASIC_MODE, 0x10, 0xc012), Some(0xef));
    assert_eq!(s.first_write(Event::ADVANCE_MODE, 0x10, 0xc012), Some(0xf7));
    let r0 = sec(&s, Event(0x1002));
    assert_eq!(r0.tag, *b"C1R0");
    assert!(r0.records.iter().any(|r| r.op
        == Op {
            kind: OpKind::R0Limits,
            reg: 0x3719_3719,
            val: 0
        }));
}

#[test]
#[ignore = "needs local RTAIODAT.DAT"]
fn every_blob_parses() {
    let data = load();
    let db = rtaiodat::Database::parse(&data).unwrap_or_else(|e| panic!("{e}"));
    let mut counts: BTreeMap<(String, u16), usize> = BTreeMap::new();
    let mut events: BTreeSet<(String, u32, String)> = BTreeSet::new();
    let mut ops: BTreeSet<String> = BTreeSet::new();
    for blob in db.blobs() {
        for sect in db.sections(blob).filter(|s| s.tag == "RTKAMPI") {
            let script =
                Script::parse(sect.payload).unwrap_or_else(|e| panic!("blob {}: {e}", blob.name));
            for r in &script.sections {
                if script.format == Format::Legacy {
                    events.insert((r.tag_str(), r.event.0, format!("flags={}", r.flags)));
                    for rec in &r.records {
                        let d = rec.op.to_string();
                        ops.insert(d.split_whitespace().next().unwrap_or("").to_string());
                    }
                }
            }
            *counts
                .entry((format!("{:?}", script.format), script.amp_type))
                .or_default() += 1;
        }
    }
    println!("RTKAMPI sections by (format, amp_type): {counts:#x?}");
    println!("legacy (tag, event, flags): {events:?}");
    println!("legacy op mnemonics: {ops:?}");
    assert_eq!(counts.values().sum::<usize>(), 145);
    assert!(counts.keys().any(|(f, _)| f == "Legacy"));
}

#[test]
#[ignore = "needs local RTAIODAT.DAT"]
fn razer_legacy_init() {
    let data = load();
    let db = rtaiodat::Database::parse(&data).unwrap_or_else(|e| panic!("{e}"));
    for name in ["Razer_3003", "Razer_3004"] {
        let blob = db
            .blobs()
            .iter()
            .find(|b| b.name == name)
            .unwrap_or_else(|| panic!("no blob {name}"));
        let payload = db
            .sections(blob)
            .find(|s| s.tag == "RTKAMPI")
            .unwrap_or_else(|| panic!("no RTKAMPI"))
            .payload;
        let s = Script::parse(payload).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.format, Format::Legacy);
        assert_eq!(s.slaves, [0x20]);
        for sec in &s.sections {
            println!(
                "{name}: event {} tag {} flags {}",
                sec.event,
                sec.tag_str(),
                sec.flags
            );
            if sec.event == Event::INIT {
                for r in &sec.records {
                    println!("  {r}");
                }
            }
        }
    }
}

#[test]
#[ignore = "needs a second, newer RTAIODAT.DAT (from a later Realtek driver package, e.g. via Windows Update) via env RTAIODAT_NEW"]
fn razer_300e_init_lowers() {
    let path = std::env::var("RTAIODAT_NEW").unwrap_or_else(|_| panic!("set RTAIODAT_NEW"));
    let data = std::fs::read(path).unwrap_or_else(|e| panic!("read: {e}"));
    let db = rtaiodat::Database::parse(&data).unwrap_or_else(|e| panic!("{e}"));
    let blob = db
        .blobs_for_ssid(0x1a58_300e)
        .find(|b| b.name == "Razer_300E")
        .unwrap_or_else(|| panic!("no Razer_300E"));
    let payload = db
        .sections(blob)
        .find(|s| s.tag == "RTKAMPI")
        .unwrap_or_else(|| panic!("no RTKAMPI"))
        .payload;
    let s = Script::parse(payload).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.chip().map(|c| c.name), Some("RT1318"));
    let ops: Vec<_> = s.lowered(Event::INIT).collect();
    let writes = ops
        .iter()
        .filter(|o| matches!(o, BusOp::Write { slave7: 0x10, .. }))
        .count();
    assert_eq!(writes, 611);
    assert!(
        ops.iter()
            .all(|o| matches!(o, BusOp::Write { slave7: 0x10, .. }))
    );
}
