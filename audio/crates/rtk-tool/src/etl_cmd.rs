//! `rtk etl`: decode an ETW trace of the Realtek HDA driver (`RTKVHD64.sys`).
//!
//! Message numbers, GUIDs and argument layouts come from the static analysis
//! in `audio/WINDOWS-TRACE.md`:
//! - WPP `{dded930c-…}` #0x1d: one record per codec verb
//!   (`index, Command, Response u64, D-state, original command, µs, NTSTATUS`);
//!   #0x28 COEF write (`index, setData, mask, newValue, mode, status`), #0x29
//!   COEF read (`status, index, value`), both on the vendor NID 0x20.
//! - WPP `{72fe4ef6-…}`: the RtkAmp/SmartAMP source file (V/I sense).
//! - Manifest provider `{3c9fef08-…}`: 101 `VerbTransfer`, 200 `NewStream`,
//!   202 `SetStreamState`, 204 `StreamFormat`, 10 `PowerChange`.
//!
//! The verb stream (WPP 0x1d plus the per-COEF writes/reads of 0x28/0x29) is
//! replayed through [`hda_bridge::Decoder`] to recover RT1316 register
//! accesses on the codec's I2C bridge.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use etl::{Etl, Event, Guid, Kind, Message, Record};
use hda_bridge::{BridgeLayout, Decoded, Decoder, Transaction, Verb};

/// RTKVHD64 verb/COEF source file.
pub const VERB_GUID: Guid = Guid::from_fields(
    0xdded_930c,
    0x94d8,
    0xfb68,
    [0x60, 0x1c, 0xbc, 0x62, 0xa7, 0xc7, 0x45, 0x14],
);
/// RTKVHD64 RtkAmp/SmartAMP source file (V/I sense, amp scripts).
pub const AMP_GUID: Guid = Guid::from_fields(
    0x72fe_4ef6,
    0xf764,
    0xb9bd,
    [0xa0, 0x8e, 0x4b, 0xd5, 0xa1, 0x6b, 0xe0, 0xe5],
);
/// RTKVHD64 manifest provider (unregistered, no name).
pub const PROVIDER: Guid = Guid::from_fields(
    0x3c9f_ef08,
    0xfa30,
    0x4c6f,
    [0xb9, 0xb6, 0xb8, 0x32, 0x9e, 0x81, 0x6d, 0x5b],
);

/// Source file whose #0xa/#0xb/#0x10 bracket every V/I start/stop with
/// stream-tag and 48000/2/24/32 arguments: most likely the private capture
/// DMA (pool tag `PAMD`). Inferred from the trace, not from the decompile.
pub const DMA_GUID: Guid = Guid::from_fields(
    0x1582_ac8d,
    0x9a3b,
    0x23cc,
    [0xfb, 0x20, 0x15, 0x09, 0xe8, 0x83, 0x55, 0x49],
);

const MSG_VERB: u16 = 0x1d;
const MSG_COEF_WRITE: u16 = 0x28;
const MSG_COEF_READ: u16 = 0x29;

#[derive(Debug, Clone, Copy, Default, clap::Args)]
#[expect(clippy::struct_excessive_bools, reason = "independent CLI switches")]
pub struct Opts {
    /// Also list unknown WPP messages and manifest events with their raw arguments.
    #[arg(long)]
    pub unknown: bool,
    /// Also list manifest `VerbTransfer` events (first verb of each batch only).
    #[arg(long)]
    pub etw_verbs: bool,
    /// List bridge COEF verbs individually as well as the decoded I2C accesses.
    #[arg(long)]
    pub raw_bridge: bool,
    /// Print only the record counts.
    #[arg(long = "counts")]
    pub counts_only: bool,
}

#[derive(Debug, clap::Args)]
pub struct EtlArgs {
    /// The .etl file.
    path: PathBuf,
    /// Bridge layout of the traced codec, as codec ID.
    #[arg(long, default_value = "0x10ec0274", value_parser = crate::parse_codec)]
    codec: u32,
    #[command(flatten)]
    opts: Opts,
}

/// `rtk etl`.
pub fn command(args: &EtlArgs) -> Result<String> {
    let layout = hda_bridge::layout::for_codec(args.codec)
        .with_context(|| format!("no bridge layout for codec {:#010x}", args.codec))?;
    run(&args.path, layout, args.opts)
}

/// Little-endian `u32` argument `i`.
fn arg32(args: &[u8], i: usize) -> Option<u32> {
    args.get(i * 4..i * 4 + 4)?
        .try_into()
        .ok()
        .map(u32::from_le_bytes)
}

fn arg64(args: &[u8], at: usize) -> Option<u64> {
    args.get(at..at + 8)?
        .try_into()
        .ok()
        .map(u64::from_le_bytes)
}

fn hex(bytes: &[u8]) -> String {
    crate::hex_join(bytes, "", "")
}

/// The u32 words of an argument blob, plus any trailing bytes in hex.
fn words(args: &[u8]) -> String {
    let mut s: Vec<String> = args
        .chunks(4)
        .map(|c| {
            <[u8; 4]>::try_from(c).map_or_else(
                |_| format!("+{}", hex(c)),
                |w| format!("{:#x}", u32::from_le_bytes(w)),
            )
        })
        .collect();
    if s.len() > 16 {
        s.truncate(16);
        s.push("…".to_owned());
    }
    let mut out = s.join(" ");
    if let Some(text) = utf16_text(args) {
        let _ = write!(out, " {text:?}");
    }
    out
}

/// Printable UTF-16LE text somewhere in `args` (WPP `%ws` arguments), if any
/// run of at least four ASCII characters exists.
fn utf16_text(args: &[u8]) -> Option<String> {
    let units: Vec<u16> = args
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    units
        .split(|&u| !(0x20..0x7f).contains(&u))
        .filter(|run| run.len() >= 4)
        .map(String::from_utf16_lossy)
        .reduce(|a, b| format!("{a}|{b}"))
}

/// UTF-16LE string at the start of `bytes` (up to NUL).
fn wstr(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Short name of a 12-bit (or 4-bit) HDA verb.
fn verb_name(v: Verb) -> String {
    let v12 = v.cmd >> 8;
    let name = match v12 {
        0xf00 => "GET_PARAM",
        0xf01 => "GET_CONNECT_SEL",
        0xf02 => "GET_CONN_LIST",
        0xf05 => "GET_POWER",
        0xf06 => "GET_STREAMID",
        0xf07 => "GET_PINCTL",
        0xf08 => "GET_UNSOL",
        0xf09 => "GET_PIN_SENSE",
        0xf0c => "GET_EAPD",
        0xf0d => "GET_DIGI_CONVERT",
        0xf15..=0xf1a => "GET_GPIO",
        0xf1c => "GET_CONFIG_DEFAULT",
        0xf20 => "GET_SUBSYSTEM_ID",
        0xd00 => "GET_COEF_INDEX",
        0xc00 => "GET_PROC_COEF",
        0x701 => "SET_CONNECT_SEL",
        0x705 => "SET_POWER",
        0x706 => "SET_STREAMID",
        0x707 => "SET_PINCTL",
        0x708 => "SET_UNSOL",
        0x709 => "EXEC_PIN_SENSE",
        0x70c => "SET_EAPD",
        0x70d => "SET_DIGI_CONVERT_1",
        0x70e => "SET_DIGI_CONVERT_2",
        0x704 => "SET_SDI_SELECT",
        0xf04 => "GET_SDI_SELECT",
        0x715..=0x71a => "SET_GPIO",
        0x71c..=0x71f => "SET_CONFIG_DEFAULT",
        0x720..=0x723 => "SET_SUBSYSTEM_ID",
        0x7ff => "RESET",
        _ => match v.verb4() {
            0x2 => "SET_STREAM_FORMAT",
            0x3 => "SET_AMP_GAIN_MUTE",
            0x4 => "SET_PROC_COEF",
            0x5 => "SET_COEF_INDEX",
            0xa => "GET_STREAM_FORMAT",
            0xb => "GET_AMP_GAIN_MUTE",
            _ => "",
        },
    };
    name.to_owned()
}

/// `nid 0x18 0x707 0x20` for 12-bit verbs, `nid 0x07 0x3 0x7017` for 4-bit ones.
fn fmt_verb(v: Verb, response: Option<u32>) -> String {
    let resp = response.map_or_else(String::new, |r| format!(" -> {r:#010x}"));
    let body = if matches!(v.verb4(), 0x2..=0x5 | 0xa | 0xb) {
        format!("{:#x} {:#06x}", v.verb4(), v.payload16())
    } else {
        format!("{:#05x} {:#04x}", v.cmd >> 8, v.cmd & 0xff)
    };
    format!("nid {:#04x} {body}{resp}  {}", v.nid, verb_name(v))
}

fn fmt_txn(t: &Transaction, done: bool) -> String {
    let data = t.data.map_or_else(String::new, |d| format!("{d:#04x}"));
    if t.ctrl.read {
        if done {
            format!(
                "AMP  rd slave {:#04x} reg {:#06x} -> {data}",
                t.slave, t.addr
            )
        } else {
            format!(
                "AMP  rd slave {:#04x} reg {:#06x} (started)",
                t.slave, t.addr
            )
        }
    } else {
        format!(
            "AMP  WR slave {:#04x} reg {:#06x} = {data}",
            t.slave, t.addr
        )
    }
}

/// A decoded trace line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub seconds: f64,
    pub text: String,
}

/// Turns records into timeline lines and counts.
#[derive(Debug)]
pub struct Timeline {
    opts: Opts,
    decoder: Decoder,
    freq: f64,
    pub counts: BTreeMap<String, usize>,
    pub lines: Vec<Line>,
}

impl Timeline {
    #[must_use]
    pub fn new(layout: &'static BridgeLayout, freq: f64, opts: Opts) -> Self {
        Self {
            opts,
            decoder: Decoder::new(layout),
            freq,
            counts: BTreeMap::new(),
            lines: Vec::new(),
        }
    }

    fn push(&mut self, seconds: f64, text: String) {
        self.lines.push(Line { seconds, text });
    }

    /// Feeds one verb (with response) through the bridge decoder.
    fn verb(&mut self, t: f64, v: Verb, response: Option<u32>, tag: &str) {
        let is_bridge_coef = v.coef().is_some();
        if self.opts.raw_bridge || !is_bridge_coef {
            self.push(t, format!("{tag} {}", fmt_verb(v, response)));
        }
        match self.decoder.feed(v, response) {
            Some(Decoded::I2c(txn)) => self.push(t, fmt_txn(&txn, false)),
            Some(Decoded::ReadDone(txn)) => self.push(t, fmt_txn(&txn, true)),
            Some(Decoded::Coef { index, value }) if !self.opts.raw_bridge => {
                self.push(t, format!("COEF WR {index:#04x} = {value:#06x}"));
            }
            Some(Decoded::CoefRead { index, value }) if !self.opts.raw_bridge => {
                self.push(t, format!("COEF rd {index:#04x} -> {value:#06x}"));
            }
            _ => {}
        }
    }

    fn message(&mut self, t: f64, m: &Message<'_>) {
        let guid = m.guid.unwrap_or_default();
        let key = format!("wpp {guid} #{:#x}", m.number);
        *self.counts.entry(key).or_default() += 1;
        let args = m.args;
        match (guid, m.number) {
            (VERB_GUID, MSG_VERB) => {
                let (Some(cmd), Some(resp)) = (arg32(args, 1), arg64(args, 8)) else {
                    return;
                };
                let valid = resp >> 63 != 0;
                let response = valid.then_some((resp & 0xffff_ffff) as u32);
                let mut tag = String::from("VERB");
                if let Some(st) = arg32(args, 7).filter(|&s| s != 0) {
                    let _ = write!(tag, "[status {st:#x}]");
                }
                self.verb(t, Verb::from_word(cmd), response, &tag);
            }
            (VERB_GUID, MSG_COEF_WRITE) => {
                // Args 2 and 5 are documented as mask and NTSTATUS, but the
                // bridge writes log 0 and 0xc0000001 although they work.
                let (Some(idx), Some(a2), Some(val), Some(a5)) = (
                    arg32(args, 0),
                    arg32(args, 2),
                    arg32(args, 3),
                    arg32(args, 5),
                ) else {
                    return;
                };
                let tag = format!("COEFW[{a2:#x} {a5:#x}]");
                let [i, v] = [idx, val].map(|x| (x & 0xffff) as u16);
                self.verb(t, Verb::set_coef_index(i), None, &tag);
                self.verb(t, Verb::set_proc_coef(v), None, &tag);
            }
            (VERB_GUID, MSG_COEF_READ) => {
                let (Some(st), Some(idx), Some(val)) =
                    (arg32(args, 0), arg32(args, 1), arg32(args, 2))
                else {
                    return;
                };
                let tag = format!("COEFR[st {st:#x}]");
                self.verb(t, Verb::set_coef_index((idx & 0xffff) as u16), None, &tag);
                self.verb(t, Verb::get_proc_coef(), Some(val), &tag);
            }
            (AMP_GUID, n) => {
                let what = match n {
                    0x71 => "render pin state -> V/I trigger",
                    0x74 | 0x75 => "V/I start/stop",
                    0x76 => "KSSTATE write",
                    0x4d..=0x4f => "amp scan/load",
                    0x85 => "V/I phase? (seen: 0 scan, 1 start, 2 stop)",
                    _ => "",
                };
                if !what.is_empty() || self.opts.unknown {
                    self.push(t, format!("AMPMSG #{n:#x} {what} [{}]", words(args)));
                }
            }
            (DMA_GUID, n @ (0xa | 0xb | 0x10)) => {
                let what = match n {
                    0xa => "alloc (tag?, ms?)",
                    0xb => "free",
                    _ => "format (rate, ch, valid, container)",
                };
                self.push(
                    t,
                    format!("DMAMSG #{n:#x} capture DMA {what}? [{}]", words(args)),
                );
            }
            _ if self.opts.unknown => {
                self.push(t, format!("WPP {guid} #{:#x} [{}]", m.number, words(args)));
            }
            _ => {}
        }
    }

    fn event(&mut self, t: f64, e: &Event<'_>) {
        let id = e.descriptor.id;
        *self
            .counts
            .entry(format!("evt {} id {id}", e.provider))
            .or_default() += 1;
        if e.provider != PROVIDER {
            if self.opts.unknown {
                self.push(
                    t,
                    format!("EVT {} id {id} [{}]", e.provider, words(e.payload)),
                );
            }
            return;
        }
        let p = e.payload;
        let text = match id {
            101 if self.opts.etw_verbs => arg32(p, 2).map(|cmd| {
                format!(
                    "ETWVERB n={} i={} {}",
                    arg32(p, 0).unwrap_or(0),
                    arg32(p, 1).unwrap_or(0),
                    fmt_verb(Verb::from_word(cmd), arg32(p, 3))
                )
            }),
            200 => Some(format!(
                "STREAM new obj {:#x} pin {} {}",
                arg64(p, 0).unwrap_or(0),
                arg32(p, 2).unwrap_or(0),
                wstr(p.get(12..).unwrap_or_default())
            )),
            202 => Some(format!(
                "STREAM state obj {:#x} pin {} -> KSSTATE {}",
                arg64(p, 0).unwrap_or(0),
                arg32(p, 2).unwrap_or(0),
                arg32(p, 3).map_or("?", |s| match s {
                    0 => "STOP",
                    1 => "ACQUIRE",
                    2 => "PAUSE",
                    3 => "RUN",
                    _ => "?",
                })
            )),
            204 => Some(format!(
                "STREAM format obj {:#x} tag {:#x} {} Hz {} ch {}/{} bit mask {:#x}",
                arg64(p, 0).unwrap_or(0),
                arg32(p, 2).unwrap_or(0),
                arg32(p, 3).unwrap_or(0),
                arg32(p, 4).unwrap_or(0),
                arg32(p, 6).unwrap_or(0),
                arg32(p, 5).unwrap_or(0),
                arg32(p, 7).unwrap_or(0),
            )),
            205 => Some(format!("STREAM close [{}]", words(p))),
            10 => Some(format!(
                "POWER device D{} system S{} [{}]",
                arg32(p, 0).unwrap_or(0).saturating_sub(1),
                arg32(p, 1).unwrap_or(0).saturating_sub(1),
                words(p)
            )),
            1 => Some("DRIVER CommonInit start".to_owned()),
            4 => Some("DRIVER CommonInit end".to_owned()),
            100 | 101 | 201 | 203 | 11 => None,
            _ if self.opts.unknown => Some(format!("EVT id {id} [{}]", words(p))),
            _ => None,
        };
        if let Some(text) = text {
            self.push(t, text);
        }
    }

    pub fn record(&mut self, r: &Record<'_>) {
        #[expect(clippy::cast_precision_loss, reason = "display-only time conversion")]
        let t = r.timestamp.unwrap_or(0) as f64 / self.freq;
        match &r.kind {
            Kind::Message(m) => self.message(t, m),
            Kind::Event(e) => self.event(t, e),
            Kind::System(s) => {
                *self
                    .counts
                    .entry(format!(
                        "system type {:#x} hook {:#06x}",
                        s.header_type, s.hook_id
                    ))
                    .or_default() += 1;
            }
            Kind::Classic(c) => {
                *self
                    .counts
                    .entry(format!("classic {}", c.guid))
                    .or_default() += 1;
            }
            Kind::Other { marker, .. } => {
                *self
                    .counts
                    .entry(format!("other marker {:#04x}", marker >> 24))
                    .or_default() += 1;
            }
        }
    }

    #[must_use]
    pub fn render(&self) -> String {
        let mut o = String::new();
        let mut counts: Vec<_> = self.counts.iter().collect();
        counts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let _ = writeln!(o, "# record counts");
        for (k, n) in counts {
            let _ = writeln!(o, "# {n:6} {k}");
        }
        if !self.opts.counts_only {
            for l in &self.lines {
                let _ = writeln!(o, "{:12.6} {}", l.seconds, l.text);
            }
        }
        o
    }
}

/// Reads and decodes `path`.
pub fn run(path: &Path, layout: &'static BridgeLayout, opts: Opts) -> Result<String> {
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let etl = Etl::parse(&data).with_context(|| format!("parsing {}", path.display()))?;
    let header = etl.logfile_header();
    #[expect(clippy::cast_precision_loss, reason = "display-only time conversion")]
    let freq = header.as_ref().map_or(1e7, |h| {
        if h.perf_freq > 0 {
            h.perf_freq as f64
        } else {
            1e7
        }
    });
    let all = etl.records();
    let mut tl = Timeline::new(layout, freq, opts);
    for r in &all.records {
        tl.record(r);
    }
    let mut out = String::new();
    if let Some(h) = header {
        writeln!(
            out,
            "# build {} cpus {} clock {} freq {} buffers {} lost events {} buffers {}; times are seconds on the session clock (QPC: since boot)",
            h.os_build,
            h.processors,
            h.clock_type,
            h.perf_freq,
            h.buffers_written,
            h.events_lost,
            h.buffers_lost
        )?;
    }
    for e in &all.errors {
        writeln!(out, "# decode error: {e}")?;
    }
    out.push_str(&tl.render());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hda_bridge::layout::ALC225;
    use hda_bridge::{Encoder, Width};

    fn wpp(number: u16, args: &[u8]) -> Record<'_> {
        Record {
            buffer: 0,
            offset: 0,
            processor: 0,
            timestamp: Some(10_000_000),
            kind: Kind::Message(Message {
                number,
                flags: 0xaa,
                sequence: None,
                guid: Some(VERB_GUID),
                component_id: None,
                thread_id: None,
                process_id: None,
                args,
            }),
        }
    }

    fn verb_args(v: Verb, resp: Option<u32>) -> Vec<u8> {
        let r = resp.map_or(0, |r| 1_u64 << 63 | u64::from(r));
        let mut a = Vec::new();
        a.extend(0_u32.to_le_bytes());
        a.extend(v.word().to_le_bytes());
        a.extend(r.to_le_bytes());
        a.extend(
            [0_u32, v.word(), 100, 0]
                .iter()
                .flat_map(|x| x.to_le_bytes()),
        );
        a
    }

    #[test]
    fn reconstructs_amp_write_from_verb_records() {
        let txn = Transaction::write(0x10, 0xc00b, 0xb7, Width::Four, Width::One);
        let verbs = Encoder::new(&ALC225).encode(&txn);
        let args: Vec<_> = verbs.iter().map(|v| verb_args(*v, Some(0))).collect();
        let pin = verb_args(Verb::new(0x18, 0x707, 0x20), Some(0));
        let mut tl = Timeline::new(&ALC225, 1e7, Opts::default());
        for a in &args {
            tl.record(&wpp(MSG_VERB, a));
        }
        tl.record(&wpp(MSG_VERB, &pin));
        let text: Vec<_> = tl.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "AMP  WR slave 0x10 reg 0xc00b = 0xb7",
                "VERB nid 0x18 0x707 0x20 -> 0x00000000  SET_PINCTL"
            ]
        );
        assert!((tl.lines[0].seconds - 1.0).abs() < 1e-9);
        assert_eq!(
            tl.counts[&format!("wpp {VERB_GUID} #0x1d")],
            verbs.len() + 1
        );
    }

    #[test]
    fn coef_records_feed_the_decoder() {
        let c = ALC225.coef;
        let mut tl = Timeline::new(&ALC225, 1e7, Opts::default());
        let w = |idx: u16, val: u16| -> Vec<u8> {
            [u32::from(idx), u32::from(val), 0xffff, u32::from(val), 0, 0]
                .iter()
                .flat_map(|x| x.to_le_bytes())
                .collect()
        };
        let writes = [
            w(c.slave, 0x10),
            w(c.reg_hi.unwrap_or(0), 0),
            w(c.reg, 0xc172),
            w(c.ctrl, 0xb037),
        ];
        for a in &writes {
            tl.record(&wpp(MSG_COEF_WRITE, a));
        }
        let read: Vec<u8> = [0_u32, u32::from(c.rdata_lo), 0x1316]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        tl.record(&wpp(MSG_COEF_READ, &read));
        let text: Vec<_> = tl.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "AMP  rd slave 0x10 reg 0xc172 (started)",
                "AMP  rd slave 0x10 reg 0xc172 -> 0x1316"
            ]
        );
    }

    #[test]
    fn stream_state_and_unknown_messages() {
        let mut payload = Vec::new();
        payload.extend(0xffff_8000_u64.to_le_bytes());
        payload.extend([1_u32, 3].iter().flat_map(|x| x.to_le_bytes()));
        let rec = Record {
            buffer: 0,
            offset: 0,
            processor: 0,
            timestamp: Some(0),
            kind: Kind::Event(Event {
                provider: PROVIDER,
                descriptor: etl::EventDescriptor {
                    id: 202,
                    ..Default::default()
                },
                flags: 0,
                property: 0,
                thread_id: 0,
                process_id: 0,
                activity: Guid::default(),
                extended: Vec::new(),
                payload: &payload,
            }),
        };
        let mut tl = Timeline::new(
            &ALC225,
            1e7,
            Opts {
                unknown: true,
                ..Opts::default()
            },
        );
        tl.record(&rec);
        tl.record(&wpp(0x5, &[1, 0, 0, 0, 7]));
        let text: Vec<_> = tl.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "STREAM state obj 0xffff8000 pin 1 -> KSSTATE RUN",
                "WPP dded930c-94d8-fb68-601c-bc62a7c74514 #0x5 [0x1 +07]"
            ]
        );
    }
}
