//! Minimal reader for Windows ETW log files (`.etl`).
//!
//! An `.etl` file is a sequence of fixed-size buffers. Each buffer starts with
//! a 72-byte `WMI_BUFFER_HEADER` followed by 8-byte aligned records. Every
//! record starts with a 32-bit marker whose top byte says which header follows:
//!
//! | marker top byte | header | size field |
//! |---|---|---|
//! | `0x90` (`TRACE_HEADER_FLAG \| TRACE_MESSAGE`) | WPP `MESSAGE_TRACE_HEADER` | low 16 bits of the marker |
//! | `0xc0` + type 1-4, 0x10, 0x11 | system / compact / perfinfo header | `u16` at +4 |
//! | `0xc0` + type 0x12, 0x13 | `EVENT_HEADER` (manifest / `TraceLogging`) | `u16` at +0 |
//! | `0xc0` + type 0x0a, 0x14 | classic `EVENT_TRACE_HEADER` | `u16` at +0 |
//! | anything else with bit 31 set | skipped | low 16 bits of the marker |
//!
//! The first record of the file is the session's `TRACE_LOGFILE_HEADER`
//! (a system record), which carries the timer frequency and clock type.
//! WPP argument bytes and manifest payloads are returned raw: decoding them
//! needs the provider's TMF or manifest, which is the caller's business.
//!
//! Layouts follow the public `evntcons.h`/`evntrace.h` structures and the
//! layouts observed in real files; nothing here needs the Windows SDK.

use std::fmt;

/// Size of `WMI_BUFFER_HEADER`.
pub const BUFFER_HEADER_LEN: usize = 72;
/// Size of `EVENT_HEADER` as stored in a 64-bit log.
pub const EVENT_HEADER_LEN: usize = 80;
/// Size of `MESSAGE_TRACE_HEADER` (marker + message number/flags).
pub const MESSAGE_HEADER_LEN: usize = 8;

/// `MESSAGE_TRACE_HEADER` option flags (`TRACE_MESSAGE_*`).
pub mod message_flags {
    pub const SEQUENCE: u16 = 0x01;
    pub const GUID: u16 = 0x02;
    pub const COMPONENT_ID: u16 = 0x04;
    pub const TIMESTAMP: u16 = 0x08;
    pub const PERFORMANCE_TIMESTAMP: u16 = 0x10;
    pub const SYSTEM_INFO: u16 = 0x20;
}

/// `TRACE_HEADER_TYPE_*` values used in record markers.
pub mod header_type {
    pub const SYSTEM32: u8 = 0x01;
    pub const SYSTEM64: u8 = 0x02;
    pub const COMPACT32: u8 = 0x03;
    pub const COMPACT64: u8 = 0x04;
    pub const FULL_HEADER32: u8 = 0x0a;
    pub const PERFINFO32: u8 = 0x10;
    pub const PERFINFO64: u8 = 0x11;
    pub const EVENT_HEADER32: u8 = 0x12;
    pub const EVENT_HEADER64: u8 = 0x13;
    pub const FULL_HEADER64: u8 = 0x14;
}

/// `EVENT_HEADER_FLAG_EXTENDED_INFO`.
const EVENT_FLAG_EXTENDED_INFO: u16 = 0x01;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("file too short for a buffer header ({0} bytes)")]
    TooShort(usize),
    #[error("implausible buffer size {0:#x}")]
    BufferSize(u32),
    #[error("buffer {buffer}: record at {offset:#x} runs past the buffer end")]
    Truncated { buffer: usize, offset: usize },
    #[error("buffer {buffer}: bad record size {size:#x} at {offset:#x}")]
    RecordSize {
        buffer: usize,
        offset: usize,
        size: usize,
    },
}

/// Little-endian field readers over a byte slice (all bounds-checked).
#[derive(Debug, Clone, Copy)]
struct Le<'a>(&'a [u8]);

impl Le<'_> {
    fn bytes<const N: usize>(self, at: usize) -> Option<[u8; N]> {
        self.0.get(at..at.checked_add(N)?)?.try_into().ok()
    }
    fn u8(self, at: usize) -> Option<u8> {
        self.0.get(at).copied()
    }
    fn u16(self, at: usize) -> Option<u16> {
        self.bytes(at).map(u16::from_le_bytes)
    }
    fn u32(self, at: usize) -> Option<u32> {
        self.bytes(at).map(u32::from_le_bytes)
    }
    fn u64(self, at: usize) -> Option<u64> {
        self.bytes(at).map(u64::from_le_bytes)
    }
    fn i64(self, at: usize) -> Option<i64> {
        self.bytes(at).map(i64::from_le_bytes)
    }
    fn guid(self, at: usize) -> Option<Guid> {
        self.bytes(at).map(Guid)
    }
}

/// A GUID in its in-memory (mixed-endian) byte order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// Parses `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, with or without braces.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('{').trim_end_matches('}');
        let parts: Vec<&str> = s.split('-').collect();
        let [p1, p2, p3, p4, p5] = parts[..] else {
            return None;
        };
        if [p1.len(), p2.len(), p3.len(), p4.len(), p5.len()] != [8, 4, 4, 4, 12] {
            return None;
        }
        let d1 = u32::from_str_radix(p1, 16).ok()?;
        let d2 = u16::from_str_radix(p2, 16).ok()?;
        let d3 = u16::from_str_radix(p3, 16).ok()?;
        let tail = u64::from_str_radix(&format!("{p4}{p5}"), 16).ok()?;
        Some(Self::from_fields(d1, d2, d3, tail.to_be_bytes()))
    }

    /// Builds a GUID from its `Data1..Data4` fields.
    #[must_use]
    pub const fn from_fields(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        let a = d1.to_le_bytes();
        let b = d2.to_le_bytes();
        let c = d3.to_le_bytes();
        Self([
            a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4],
            d4[5], d4[6], d4[7],
        ])
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a0, a1, a2, a3, b0, b1, c0, c1, d4 @ ..] = self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-",
            u32::from_le_bytes([a0, a1, a2, a3]),
            u16::from_le_bytes([b0, b1]),
            u16::from_le_bytes([c0, c1])
        )?;
        for (i, x) in d4.iter().enumerate() {
            if i == 2 {
                f.write_str("-")?;
            }
            write!(f, "{x:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{{self}}}")
    }
}

/// The parts of `WMI_BUFFER_HEADER` a reader needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferHeader {
    pub buffer_size: u32,
    pub saved_offset: u32,
    pub timestamp: i64,
    pub sequence: i64,
    pub processor: u8,
    pub logger_id: u16,
    /// Bytes in use (`Offset`), including the header.
    pub filled: u32,
    pub flags: u16,
    pub buffer_type: u16,
}

impl BufferHeader {
    fn parse(b: Le<'_>) -> Option<Self> {
        Some(Self {
            buffer_size: b.u32(0)?,
            saved_offset: b.u32(4)?,
            timestamp: b.i64(0x10)?,
            sequence: b.i64(0x18)?,
            processor: b.u8(0x28)?,
            logger_id: b.u16(0x2a)?,
            filled: b.u32(0x30)?,
            flags: b.u16(0x34)?,
            buffer_type: b.u16(0x36)?,
        })
    }

    /// End of the record area: `Offset`, or `SavedOffset` when that is unset.
    fn end(&self) -> usize {
        let size = self.buffer_size as usize;
        [self.filled, self.saved_offset]
            .into_iter()
            .map(|o| o as usize)
            .find(|&o| o > BUFFER_HEADER_LEN && o <= size)
            .unwrap_or(BUFFER_HEADER_LEN)
    }
}

/// `TRACE_LOGFILE_HEADER` (64-bit layout), from the file's first record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogfileHeader {
    pub buffer_size: u32,
    /// OS build number (`ProviderVersion`).
    pub os_build: u32,
    pub processors: u32,
    pub log_file_mode: u32,
    pub buffers_written: u32,
    pub pointer_size: u32,
    pub events_lost: u32,
    /// Boot time as a FILETIME (100 ns since 1601).
    pub boot_time: i64,
    /// Timestamp units per second (QPC frequency for clock type 1).
    pub perf_freq: i64,
    /// Session start as a FILETIME.
    pub start_time: i64,
    /// 1 = QPC, 2 = system time, 3 = CPU cycle counter.
    pub clock_type: u32,
    pub buffers_lost: u32,
}

impl LogfileHeader {
    /// Parses the payload of the logfile-header system record.
    fn parse(p: Le<'_>) -> Option<Self> {
        Some(Self {
            buffer_size: p.u32(0)?,
            os_build: p.u32(8)?,
            processors: p.u32(0xc)?,
            log_file_mode: p.u32(0x20)?,
            buffers_written: p.u32(0x24)?,
            pointer_size: p.u32(0x2c)?,
            events_lost: p.u32(0x30)?,
            boot_time: p.i64(0xf8)?,
            perf_freq: p.i64(0x100)?,
            start_time: p.i64(0x108)?,
            clock_type: p.u32(0x110)?,
            buffers_lost: p.u32(0x114)?,
        })
    }

    /// Converts a record timestamp to seconds on the session clock
    /// (seconds since boot for QPC).
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "display-only time conversion")]
    pub fn seconds(&self, timestamp: i64) -> f64 {
        let freq = if self.perf_freq > 0 {
            self.perf_freq
        } else {
            10_000_000
        };
        timestamp as f64 / freq as f64
    }
}

/// A WPP message (`TraceMessage`/`WmiTraceMessage`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message<'a> {
    pub number: u16,
    pub flags: u16,
    pub sequence: Option<u32>,
    /// Message GUID (one per source file for WPP).
    pub guid: Option<Guid>,
    pub component_id: Option<u32>,
    pub thread_id: Option<u32>,
    pub process_id: Option<u32>,
    /// Raw argument bytes, in call order.
    pub args: &'a [u8],
}

/// `EVENT_DESCRIPTOR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventDescriptor {
    pub id: u16,
    pub version: u8,
    pub channel: u8,
    pub level: u8,
    pub opcode: u8,
    pub task: u16,
    pub keyword: u64,
}

/// One `EVENT_HEADER_EXTENDED_DATA_ITEM`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtendedItem<'a> {
    pub ext_type: u16,
    pub data: &'a [u8],
}

/// A manifest-based (or `TraceLogging`) event with an `EVENT_HEADER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event<'a> {
    pub provider: Guid,
    pub descriptor: EventDescriptor,
    pub flags: u16,
    pub property: u16,
    pub thread_id: u32,
    pub process_id: u32,
    pub activity: Guid,
    pub extended: Vec<ExtendedItem<'a>>,
    pub payload: &'a [u8],
}

/// A kernel/system record (logfile header, perfinfo, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct System<'a> {
    pub header_type: u8,
    pub version: u16,
    /// `HookId`: group << 8 | type.
    pub hook_id: u16,
    pub payload: &'a [u8],
}

/// A classic (`EVENT_TRACE_HEADER`) event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classic<'a> {
    pub guid: Guid,
    pub class_type: u8,
    pub level: u8,
    pub version: u16,
    pub thread_id: u32,
    pub process_id: u32,
    pub payload: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind<'a> {
    Message(Message<'a>),
    Event(Event<'a>),
    System(System<'a>),
    Classic(Classic<'a>),
    /// A record type this reader does not decode.
    Other {
        marker: u32,
        raw: &'a [u8],
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record<'a> {
    pub buffer: usize,
    /// File offset of the record.
    pub offset: usize,
    pub processor: u8,
    /// Raw timestamp (see [`LogfileHeader::seconds`]), when the record has one.
    pub timestamp: Option<i64>,
    pub kind: Kind<'a>,
}

/// One buffer of the file.
#[derive(Debug, Clone, Copy)]
pub struct Buffer<'a> {
    pub index: usize,
    /// File offset of the buffer.
    pub offset: usize,
    pub header: BufferHeader,
    data: &'a [u8],
}

impl<'a> Buffer<'a> {
    /// Decodes the buffer's records in storage order. Stops at the first
    /// malformed record and reports it as the last item.
    #[must_use]
    pub fn records(&self) -> Vec<Result<Record<'a>, Error>> {
        let mut out = Vec::new();
        let end = self.header.end().min(self.data.len());
        let mut pos = BUFFER_HEADER_LEN;
        while pos + 8 <= end {
            let b = Le(&self.data[pos..end]);
            let Some(marker) = b.u32(0) else { break };
            if marker == u32::MAX || marker == 0 {
                break;
            }
            let size = match record_size(b, marker) {
                Some(s) if s >= 8 => s,
                s => {
                    out.push(Err(Error::RecordSize {
                        buffer: self.index,
                        offset: self.offset + pos,
                        size: s.unwrap_or(0),
                    }));
                    break;
                }
            };
            let Some(raw) = self.data.get(pos..pos + size).filter(|_| pos + size <= end) else {
                out.push(Err(Error::Truncated {
                    buffer: self.index,
                    offset: self.offset + pos,
                }));
                break;
            };
            let (timestamp, kind) = decode(raw, marker);
            out.push(Ok(Record {
                buffer: self.index,
                offset: self.offset + pos,
                processor: self.header.processor,
                timestamp,
                kind,
            }));
            pos += size.next_multiple_of(8);
        }
        out
    }
}

/// Record size from the marker, per the table in the crate docs.
fn record_size(b: Le<'_>, marker: u32) -> Option<usize> {
    let [_, _, ty, top] = marker.to_le_bytes();
    if top & 0x80 == 0 {
        return None;
    }
    let at4 = matches!(
        ty,
        header_type::SYSTEM32
            | header_type::SYSTEM64
            | header_type::COMPACT32
            | header_type::COMPACT64
            | header_type::PERFINFO32
            | header_type::PERFINFO64
    );
    let size = if top & 0xc0 == 0xc0 && at4 {
        b.u16(4)?
    } else {
        b.u16(0)?
    };
    Some(usize::from(size))
}

fn decode(raw: &[u8], marker: u32) -> (Option<i64>, Kind<'_>) {
    let [_, _, ty, top] = marker.to_le_bytes();
    let b = Le(raw);
    let other = || (None, Kind::Other { marker, raw });
    if top & 0xf0 == 0x90 {
        return decode_message(raw).map_or_else(other, |(t, m)| (t, Kind::Message(m)));
    }
    if top & 0xc0 != 0xc0 {
        return other();
    }
    match ty {
        header_type::EVENT_HEADER64 | header_type::EVENT_HEADER32 => {
            decode_event(raw).map_or_else(other, |(t, e)| (Some(t), Kind::Event(e)))
        }
        header_type::SYSTEM32 | header_type::SYSTEM64 => {
            decode_system(b, ty, 16, 32).map_or_else(other, |(t, s)| (t, Kind::System(s)))
        }
        header_type::COMPACT32 | header_type::COMPACT64 => {
            decode_system(b, ty, 16, 24).map_or_else(other, |(t, s)| (t, Kind::System(s)))
        }
        header_type::PERFINFO32 | header_type::PERFINFO64 => {
            decode_system(b, ty, 8, 16).map_or_else(other, |(t, s)| (t, Kind::System(s)))
        }
        header_type::FULL_HEADER32 | header_type::FULL_HEADER64 => {
            decode_classic(raw).map_or_else(other, |(t, c)| (Some(t), Kind::Classic(c)))
        }
        _ => other(),
    }
}

fn decode_system(b: Le<'_>, ty: u8, ts_at: usize, len: usize) -> Option<(Option<i64>, System<'_>)> {
    Some((
        b.i64(ts_at),
        System {
            header_type: ty,
            version: b.u16(0)?,
            hook_id: b.u16(6)?,
            payload: b.0.get(len..)?,
        },
    ))
}

fn decode_message(raw: &[u8]) -> Option<(Option<i64>, Message<'_>)> {
    use message_flags as f;
    let b = Le(raw);
    let number = b.u16(4)?;
    let flags = b.u16(6)?;
    let mut pos = MESSAGE_HEADER_LEN;
    let mut take = |n: usize| {
        let at = pos;
        pos += n;
        at
    };
    let sequence = if flags & f::SEQUENCE != 0 {
        Some(b.u32(take(4))?)
    } else {
        None
    };
    let (mut guid, mut component_id) = (None, None);
    if flags & f::COMPONENT_ID != 0 {
        component_id = Some(b.u32(take(4))?);
    } else if flags & f::GUID != 0 {
        guid = Some(b.guid(take(16))?);
    }
    let timestamp = if flags & (f::TIMESTAMP | f::PERFORMANCE_TIMESTAMP) != 0 {
        Some(b.i64(take(8))?)
    } else {
        None
    };
    let (mut thread_id, mut process_id) = (None, None);
    if flags & f::SYSTEM_INFO != 0 {
        thread_id = Some(b.u32(take(4))?);
        process_id = Some(b.u32(take(4))?);
    }
    let args = raw.get(pos..)?;
    Some((
        timestamp,
        Message {
            number,
            flags,
            sequence,
            guid,
            component_id,
            thread_id,
            process_id,
            args,
        },
    ))
}

fn decode_event(raw: &[u8]) -> Option<(i64, Event<'_>)> {
    let b = Le(raw);
    let flags = b.u16(4)?;
    let descriptor = EventDescriptor {
        id: b.u16(0x28)?,
        version: b.u8(0x2a)?,
        channel: b.u8(0x2b)?,
        level: b.u8(0x2c)?,
        opcode: b.u8(0x2d)?,
        task: b.u16(0x2e)?,
        keyword: b.u64(0x30)?,
    };
    let mut pos = EVENT_HEADER_LEN;
    let mut extended = Vec::new();
    if flags & EVENT_FLAG_EXTENDED_INFO != 0 {
        loop {
            let ext_type = b.u16(pos + 2)?;
            let linkage = b.u16(pos + 4)?;
            let len = usize::from(b.u16(pos + 6)?);
            let data = raw.get(pos + 8..pos + 8 + len)?;
            extended.push(ExtendedItem { ext_type, data });
            pos += 8 + len.next_multiple_of(8);
            if linkage & 1 == 0 {
                break;
            }
        }
    }
    Some((
        b.i64(0x10)?,
        Event {
            provider: b.guid(0x18)?,
            descriptor,
            flags,
            property: b.u16(6)?,
            thread_id: b.u32(8)?,
            process_id: b.u32(0xc)?,
            activity: b.guid(0x40)?,
            extended,
            payload: raw.get(pos..)?,
        },
    ))
}

fn decode_classic(raw: &[u8]) -> Option<(i64, Classic<'_>)> {
    let b = Le(raw);
    Some((
        b.i64(0x10)?,
        Classic {
            guid: b.guid(0x18)?,
            class_type: b.u8(4)?,
            level: b.u8(5)?,
            version: b.u16(6)?,
            thread_id: b.u32(8)?,
            process_id: b.u32(0xc)?,
            payload: raw.get(48..)?,
        },
    ))
}

/// An `.etl` file held in memory.
#[derive(Debug, Clone, Copy)]
pub struct Etl<'a> {
    data: &'a [u8],
    buffer_size: usize,
}

/// All records of a file, plus the per-buffer decode errors.
#[derive(Debug, Clone, Default)]
pub struct Records<'a> {
    /// Sorted by timestamp (stable; records without one keep storage order
    /// relative to their neighbours in the same buffer).
    pub records: Vec<Record<'a>>,
    pub errors: Vec<Error>,
}

impl<'a> Etl<'a> {
    /// Checks the first buffer header.
    ///
    /// # Errors
    /// The file is shorter than one header or the buffer size is implausible.
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        let header = BufferHeader::parse(Le(data)).ok_or(Error::TooShort(data.len()))?;
        let size = header.buffer_size;
        if !(1024..=64 << 20).contains(&size) || size % 1024 != 0 {
            return Err(Error::BufferSize(size));
        }
        Ok(Self {
            data,
            buffer_size: size as usize,
        })
    }

    #[must_use]
    pub const fn buffer_size(&self) -> usize {
        self.buffer_size
    }

    /// The buffers in file order (a trailing partial buffer is ignored).
    pub fn buffers(&self) -> impl Iterator<Item = Buffer<'a>> + use<'a> {
        let size = self.buffer_size;
        self.data
            .chunks_exact(size)
            .enumerate()
            .filter_map(move |(index, data)| {
                Some(Buffer {
                    index,
                    offset: index * size,
                    header: BufferHeader::parse(Le(data))?,
                    data,
                })
            })
    }

    /// The session header from the first record of the file.
    #[must_use]
    pub fn logfile_header(&self) -> Option<LogfileHeader> {
        let first = self.buffers().next()?.records().into_iter().next()?.ok()?;
        match first.kind {
            Kind::System(s) if s.hook_id == 0 => LogfileHeader::parse(Le(s.payload)),
            _ => None,
        }
    }

    /// Every record of every buffer, ordered by timestamp.
    #[must_use]
    pub fn records(&self) -> Records<'a> {
        let mut out = Records::default();
        for buffer in self.buffers() {
            for r in buffer.records() {
                match r {
                    Ok(r) => out.records.push(r),
                    Err(e) => out.errors.push(e),
                }
            }
        }
        // Buffers are per-processor and flushed out of order.
        out.records.sort_by_key(|r| r.timestamp.unwrap_or(i64::MIN));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MSG_GUID: Guid = Guid::from_fields(
        0xdded_930c,
        0x94d8,
        0xfb68,
        [0x60, 0x1c, 0xbc, 0x62, 0xa7, 0xc7, 0x45, 0x14],
    );
    const PROVIDER: Guid = Guid::from_fields(
        0x3c9f_ef08,
        0xfa30,
        0x4c6f,
        [0xb9, 0xb6, 0xb8, 0x32, 0x9e, 0x81, 0x6d, 0x5b],
    );

    fn pad8(v: &mut Vec<u8>) {
        while !v.len().is_multiple_of(8) {
            v.push(0);
        }
    }

    fn message(number: u16, ts: i64, args: &[u8]) -> Vec<u8> {
        let size = u16::try_from(MESSAGE_HEADER_LEN + 16 + 8 + 8 + args.len()).expect("size");
        let mut v = Vec::new();
        v.extend(size.to_le_bytes());
        v.extend([0, 0x90]);
        v.extend(number.to_le_bytes());
        v.extend(0x00aa_u16.to_le_bytes()); // GUID | TIMESTAMP | SYSTEMINFO | POINTER64
        v.extend(MSG_GUID.0);
        v.extend(ts.to_le_bytes());
        v.extend(0x238_u32.to_le_bytes());
        v.extend(4_u32.to_le_bytes());
        v.extend(args);
        pad8(&mut v);
        v
    }

    fn event(id: u16, ts: i64, payload: &[u8]) -> Vec<u8> {
        let size = u16::try_from(EVENT_HEADER_LEN + payload.len()).expect("size");
        let mut v = Vec::new();
        v.extend(size.to_le_bytes());
        v.extend(0xc013_u16.to_le_bytes());
        v.extend([0; 4]); // flags, property
        v.extend(0x4e0_u32.to_le_bytes());
        v.extend(4_u32.to_le_bytes());
        v.extend(ts.to_le_bytes());
        v.extend(PROVIDER.0);
        v.extend(id.to_le_bytes());
        v.extend([0, 0, 0x10, 0, 2, 0]); // version, channel, level, opcode, task
        v.extend([0; 8]); // keyword
        v.extend([0; 8]); // processor time
        v.extend([0; 16]); // activity
        v.extend(payload);
        pad8(&mut v);
        v
    }

    fn logfile_header() -> Vec<u8> {
        let mut p = vec![0_u8; 0x118];
        p[0..4].copy_from_slice(&0x1000_u32.to_le_bytes());
        p[8..12].copy_from_slice(&26200_u32.to_le_bytes());
        p[0x100..0x108].copy_from_slice(&10_000_000_i64.to_le_bytes());
        p[0x110..0x114].copy_from_slice(&1_u32.to_le_bytes());
        let mut v = Vec::new();
        v.extend(2_u16.to_le_bytes());
        v.extend([header_type::SYSTEM64, 0xc0]);
        v.extend(u16::try_from(32 + p.len()).expect("size").to_le_bytes());
        v.extend(0_u16.to_le_bytes()); // hook id 0 = logfile header
        v.extend([0; 24]);
        v.extend(p);
        pad8(&mut v);
        v
    }

    fn buffer(size: usize, processor: u8, records: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0_u8; BUFFER_HEADER_LEN];
        for r in records {
            v.extend(r);
        }
        let used = u32::try_from(v.len()).expect("used");
        v[0..4].copy_from_slice(&u32::try_from(size).expect("size").to_le_bytes());
        v[4..8].copy_from_slice(&used.to_le_bytes());
        v[0x28] = processor;
        v[0x30..0x34].copy_from_slice(&used.to_le_bytes());
        v.resize(size, 0xff);
        v
    }

    #[test]
    fn guid_round_trips() {
        let s = "dded930c-94d8-fb68-601c-bc62a7c74514";
        assert_eq!(Guid::parse(s), Some(MSG_GUID));
        assert_eq!(Guid::parse(&format!("{{{s}}}")), Some(MSG_GUID));
        assert_eq!(MSG_GUID.to_string(), s);
        assert_eq!(MSG_GUID.0[..4], [0x0c, 0x93, 0xed, 0xdd]);
        assert_eq!(Guid::parse("dded930c-94d8-fb68-601c"), None);
    }

    #[test]
    fn decodes_messages_events_and_header_across_buffers() {
        let args: Vec<u8> = [0_u32, 0x0205_0024]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let b0 = buffer(
            0x1000,
            0,
            &[
                logfile_header(),
                message(0x1d, 300, &args),
                event(202, 100, &[1, 2, 3]),
            ],
        );
        let b1 = buffer(0x1000, 1, &[message(0x28, 200, &[9; 5])]);
        let file = [b0, b1].concat();
        let etl = Etl::parse(&file).expect("parse");
        assert_eq!(etl.buffer_size(), 0x1000);
        let hdr = etl.logfile_header().expect("logfile header");
        assert_eq!(
            (hdr.os_build, hdr.perf_freq, hdr.clock_type),
            (26200, 10_000_000, 1)
        );
        assert!((hdr.seconds(15_000_000) - 1.5).abs() < 1e-9);

        let all = etl.records();
        assert!(all.errors.is_empty(), "{:?}", all.errors);
        let ts: Vec<_> = all.records.iter().map(|r| r.timestamp).collect();
        // The logfile header's SystemTime is zero here; then sorted by time.
        assert_eq!(ts, [Some(0), Some(100), Some(200), Some(300)]);
        let Kind::Event(e) = &all.records[1].kind else {
            panic!("not an event: {:?}", all.records[1])
        };
        assert_eq!(
            (e.provider, e.descriptor.id, e.descriptor.level),
            (PROVIDER, 202, 0x10)
        );
        assert_eq!(e.payload[..3], [1, 2, 3]);
        let Kind::Message(m) = &all.records[2].kind else {
            panic!("not a message")
        };
        assert_eq!(
            (m.number, m.guid, m.thread_id),
            (0x28, Some(MSG_GUID), Some(0x238))
        );
        assert_eq!(m.args[..5], [9; 5]);
        assert_eq!(all.records[2].processor, 1);
        let Kind::Message(m) = &all.records[3].kind else {
            panic!("not a message")
        };
        assert_eq!(m.args, &args[..]);
    }

    #[test]
    fn reports_truncated_record_and_keeps_earlier_ones() {
        let mut bad = message(0x1d, 1, &[0; 4]);
        bad[0..2].copy_from_slice(&0x0800_u16.to_le_bytes()); // claims 2 KiB
        let file = buffer(0x1000, 0, &[message(0x1d, 5, &[]), bad]);
        let all = Etl::parse(&file).expect("parse").records();
        assert_eq!(all.records.len(), 1);
        assert!(matches!(
            all.errors[..],
            [Error::Truncated { buffer: 0, .. }]
        ));
    }

    #[test]
    fn decodes_extended_items_and_skips_unknown_records() {
        let mut e = event(101, 7, &[0xaa; 4]);
        // Insert one extended item (type 3, 4 bytes) and set EXTENDED_INFO.
        let mut item = vec![0, 0, 3, 0, 0, 0, 4, 0, 1, 2, 3, 4, 0, 0, 0, 0];
        let tail = e.split_off(EVENT_HEADER_LEN);
        e.append(&mut item);
        e.extend(tail);
        let size = u16::try_from(e.len()).expect("size");
        e[0..2].copy_from_slice(&size.to_le_bytes());
        e[4] = 1;
        let mut ulong32 = vec![0_u8; 16];
        ulong32[0..4].copy_from_slice(&0xa000_0010_u32.to_le_bytes());
        let file = buffer(0x1000, 0, &[ulong32, e]);
        let all = Etl::parse(&file).expect("parse").records();
        assert_eq!(all.errors, []);
        assert!(matches!(
            all.records[0].kind,
            Kind::Other {
                marker: 0xa000_0010,
                ..
            }
        ));
        let Kind::Event(ev) = &all.records[1].kind else {
            panic!("not an event")
        };
        assert_eq!(
            ev.extended,
            [ExtendedItem {
                ext_type: 3,
                data: &[1, 2, 3, 4]
            }]
        );
        assert_eq!(ev.payload[..4], [0xaa; 4]);
    }

    #[test]
    fn rejects_bad_files() {
        assert_eq!(Etl::parse(&[0; 10]).unwrap_err(), Error::TooShort(10));
        let mut v = vec![0_u8; BUFFER_HEADER_LEN];
        v[0..4].copy_from_slice(&100_u32.to_le_bytes());
        assert_eq!(Etl::parse(&v).unwrap_err(), Error::BufferSize(100));
    }
}
