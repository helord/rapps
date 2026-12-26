//! The compiled resources of an APK: `resources.arsc` and binary XML. Only what finding an app's
//! name and icon takes. Files come from other people's apps: everything is read with bounds checks.

use std::cell::{OnceCell, RefCell};
use std::io::{Cursor, Read, Seek, SeekFrom};

pub trait File: Read + Seek + Send {}
impl<T: Read + Seek + Send> File for T {}

fn u8_at(b: &[u8], i: usize) -> Option<u8> {
    b.get(i).copied()
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?))
}

/// The chunks in `b` from `at` on: (type, header size, the whole chunk).
fn chunks(b: &[u8], mut at: usize) -> impl Iterator<Item = (u16, usize, &[u8])> {
    std::iter::from_fn(move || {
        let (kind, head, size) = (u16_at(b, at)?, u16_at(b, at + 2)? as usize, u32_at(b, at + 4)? as usize);
        let c = b.get(at..at.checked_add(size)?).filter(|_| size >= 8 && head <= size)?;
        at += size;
        Some((kind, head, c))
    })
}

/// A string pool, decoded on demand.
#[derive(Default)]
struct Pool<'a>(&'a [u8]);

impl Pool<'_> {
    fn get(&self, i: u32) -> Option<String> {
        let b = self.0;
        if i >= u32_at(b, 8)? {
            return None;
        }
        let head = u16_at(b, 2)? as usize;
        let mut at = (u32_at(b, 20)? as usize).checked_add(u32_at(b, head + i as usize * 4)? as usize)?;
        let short = u32_at(b, 16)? & 0x100 != 0;
        let (skip, len) = span(b.get(at..)?, short)?;
        at = at.checked_add(skip)?;
        Some(decode(b.get(at..at.checked_add(len)?)?, short))
    }
}

/// Where the text of a string starts and its length, both in bytes. `short`: it is UTF-8, else UTF-16.
fn span(b: &[u8], short: bool) -> Option<(usize, usize)> {
    if !short {
        let n = u16_at(b, 0)? as usize;
        return Some(if n & 0x8000 != 0 { (4, ((n & 0x7FFF) << 16 | u16_at(b, 2)? as usize) * 2) } else { (2, n * 2) });
    }
    let long = |i: usize| Some(1 + (u8_at(b, i)? >> 7) as usize);
    // First how many characters, then how many bytes
    let i = long(0)?;
    let n = u8_at(b, i)? as usize;
    Some((i + long(i)?, if n & 0x80 != 0 { (n & 0x7F) << 8 | u8_at(b, i + 1)? as usize } else { n }))
}

fn decode(b: &[u8], short: bool) -> String {
    if short {
        return String::from_utf8_lossy(b).into_owned();
    }
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Ref(u32),
    /// Alpha, red, green, blue
    Color(u32),
    Number(f32),
    /// In dp
    Size(f32),
    /// 1.0 = all of it
    Part(f32),
}

impl Value {
    pub fn number(&self) -> Option<f32> {
        match self {
            Value::Number(v) | Value::Size(v) | Value::Part(v) => Some(*v),
            Value::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
}

fn value(kind: u8, data: u32, text: impl FnOnce(u32) -> Option<String>) -> Option<Value> {
    let complex = || (data & 0xFFFF_FF00) as i32 as f32 / 256.0 / [1.0, 128.0, 32768.0, 8_388_608.0][(data >> 4 & 3) as usize];
    Some(match kind {
        0x01 | 0x07 if data != 0 => Value::Ref(data),
        0x03 => Value::Text(text(data)?),
        0x04 => Value::Number(f32::from_bits(data)),
        0x05 => Value::Size(complex()),
        0x06 => Value::Part(complex()),
        0x10 | 0x11 => Value::Number(data as i32 as f32),
        0x12 => Value::Number((data != 0) as u8 as f32),
        0x1C..=0x1F => Value::Color(data),
        _ => return None,
    })
}

/// What a value was made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub language: [u8; 2],
    pub density: u16,
    pub night: bool,
    pub sdk: u16,
}

pub const ANY_DPI: u16 = 0xFFFE;
const NO_DPI: u16 = 0xFFFF;

impl Config {
    /// What suits best has the most: of texts the Korean one, of pictures the one that fits every
    /// screen, then the finest.
    pub fn rank(&self, text: bool) -> (bool, u16, u16) {
        if text {
            let language = match &self.language {
                b"ko" => 3,
                [0, 0] => 2,
                b"en" => 1,
                _ => 0,
            };
            return (true, language, 0);
        }
        let density = match self.density {
            ANY_DPI => u16::MAX,
            NO_DPI => 160,
            d => d,
        };
        (!self.night, density, self.sdk)
    }
}

/// A `resources.arsc`. Some have more than 100 MB and are on a phone, so only what is asked for is
/// read, and never the texts of languages that are not wanted.
pub struct Table {
    file: RefCell<Box<dyn File>>,
    /// Where in the file the table is
    start: u64,
    size: u64,
    lists: OnceCell<Vec<List>>,
}

/// The values of one type of resource for one configuration.
struct List {
    /// The first half of the resources' numbers
    of: u32,
    config: Config,
    /// Where its chunk is, and that of the texts
    at: u64,
    text: u64,
    size: u64,
    head: u64,
    flags: u8,
    count: u32,
    start: u64,
}

impl Table {
    pub fn new(data: Vec<u8>) -> Self {
        let size = data.len() as u64;
        Self::within(Box::new(Cursor::new(data)), 0, size)
    }

    /// The table that is the `size` bytes of `file` from `start` on.
    pub fn within(file: Box<dyn File>, start: u64, size: u64) -> Self {
        Table { file: RefCell::new(file), start, size, lists: OnceCell::new() }
    }

    fn read(&self, at: u64, out: &mut [u8]) -> Option<()> {
        at.checked_add(out.len() as u64).filter(|&end| end <= self.size)?;
        let mut f = self.file.borrow_mut();
        f.seek(SeekFrom::Start(self.start.checked_add(at)?)).ok()?;
        f.read_exact(out).ok()
    }

    fn bytes<const N: usize>(&self, at: u64) -> Option<[u8; N]> {
        let mut b = [0; N];
        self.read(at, &mut b)?;
        Some(b)
    }

    /// The chunk at `at`, which must end before `end`: type, header size, size.
    fn chunk(&self, at: u64, end: u64) -> Option<(u16, u64, u64)> {
        let b = self.bytes::<8>(at)?;
        let (head, size) = (u16_at(&b, 2)? as u64, u32_at(&b, 4)? as u64);
        (size >= 8 && head <= size && at + size <= end).then_some((u16_at(&b, 0)?, head, size))
    }

    fn lists(&self) -> &[List] {
        self.lists.get_or_init(|| {
            let mut out = Vec::new();
            let mut at = self.bytes::<4>(0).and_then(|b| u16_at(&b, 2)).unwrap_or(12) as u64;
            let mut text = None;
            while let Some((kind, head, size)) = self.chunk(at, self.size) {
                match (kind, text) {
                    (0x0001, _) => text = Some(at),
                    (0x0200, Some(text)) => {
                        let package = self.bytes::<4>(at + 8).map_or(0, u32::from_le_bytes);
                        let (mut i, end) = (at + head, at + size);
                        while let Some((kind, head, size)) = self.chunk(i, end) {
                            if kind == 0x0201 && package < 0x100 {
                                out.extend(self.list(package << 8, i, head, size, text));
                            }
                            i += size;
                        }
                    }
                    _ => {}
                }
                at += size;
            }
            out
        })
    }

    fn list(&self, package: u32, at: u64, head: u64, size: u64, text: u64) -> Option<List> {
        let mut b = [0; 64];
        let b = &mut b[..head.min(64) as usize];
        self.read(at, b)?;
        let g = b.get(20..)?;
        let config = Config { language: [u8_at(g, 8)?, u8_at(g, 9)?], density: u16_at(g, 14)?, night: u8_at(g, 29).unwrap_or(0) & 0x30 == 0x20, sdk: u16_at(g, 24).unwrap_or(0) };
        Some(List { of: package | u8_at(b, 8)? as u32, config, at, text, size, head, flags: u8_at(b, 9)?, count: u32_at(b, 12)?, start: u32_at(b, 16)? as u64 })
    }

    /// The value of resource `id` that suits best, with its rank.
    pub fn best(&self, id: u32, text: bool) -> Option<((bool, u16, u16), Value)> {
        let mut all: Vec<_> = self.lists().iter().filter(|l| l.of == id >> 16).map(|l| (l.config.rank(text), l)).collect();
        all.sort_by_key(|l| l.0);
        all.into_iter().rev().find_map(|(rank, l)| Some((rank, self.value(l, id & 0xFFFF)?)))
    }

    fn value(&self, l: &List, index: u32) -> Option<Value> {
        // Nothing of a list is outside its chunk
        let inside = |at: u64, len: u64| at.checked_add(len).filter(|&end| end <= l.size).map(|_| l.at + at);
        let small = |at: u64| Some(u16::from_le_bytes(self.bytes(inside(at, 2)?)?));
        let word = |at: u64| Some(u32::from_le_bytes(self.bytes(inside(at, 4)?)?));
        let offset = if l.flags & 1 != 0 {
            // Only those that are there, each with its number
            let len = l.count as u64 * 4;
            let at = inside(l.head, len).filter(|_| len < 1 << 20)?;
            let mut b = vec![0; len as usize];
            self.read(at, &mut b)?;
            let i = b.chunks_exact(4).position(|c| u16_at(c, 0) == Some(index as u16))?;
            u16_at(&b, i * 4 + 2)? as u64 * 4
        } else if index >= l.count {
            return None;
        } else if l.flags & 2 != 0 {
            small(l.head + index as u64 * 2).filter(|&o| o != 0xFFFF)? as u64 * 4
        } else {
            word(l.head + index as u64 * 4).filter(|&o| o != u32::MAX)? as u64
        };
        let at = l.start + offset;
        let (size, flags) = (small(at)? as u64, small(at + 2)?);
        let text = |i| self.text(l.text, i);
        if flags & 8 != 0 {
            // Compact: the type is in the flags and the data where the key would be
            value((flags >> 8) as u8, word(at + 4)?, text)
        } else if flags & 1 != 0 {
            None
        } else {
            let [_, _, _, kind] = word(at + size)?.to_le_bytes();
            value(kind, word(at + size + 4)?, text)
        }
    }

    /// Text `i` of the pool at `pool`.
    fn text(&self, pool: u64, i: u32) -> Option<String> {
        let h = self.bytes::<28>(pool)?;
        if i >= u32_at(&h, 8)? {
            return None;
        }
        let offset = u32::from_le_bytes(self.bytes(pool + u16_at(&h, 2)? as u64 + i as u64 * 4)?);
        let at = pool + u32_at(&h, 20)? as u64 + offset as u64;
        let short = u32_at(&h, 16)? & 0x100 != 0;
        let mut b = [0; 4];
        let b = &mut b[..self.size.saturating_sub(at).min(4) as usize];
        self.read(at, b)?;
        let (skip, len) = span(b, short).filter(|s| s.1 < 1 << 20)?;
        let mut b = vec![0; len];
        self.read(at + skip as u64, &mut b)?;
        Some(decode(&b, short))
    }
}

/// Numbers the system knows the version attributes by. Their values are kept as text: a float cannot
/// hold all of them.
const VERSION: [u32; 2] = [0x0101_021B, 0x0101_0576];

#[derive(Debug, Default)]
pub struct Node {
    pub name: String,
    /// Number the system knows the attribute by (0 = none), name, value
    attrs: Vec<(u32, String, Value)>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn get(&self, name: &str) -> Option<&Value> {
        // Some packers empty the names, and leave only the number
        let known = match name {
            "label" => 0x0101_0001,
            "icon" => 0x0101_0002,
            "versionCode" => VERSION[0],
            "versionCodeMajor" => VERSION[1],
            "drawable" => 0x0101_0199,
            _ => u32::MAX,
        };
        self.attrs.iter().find(|a| a.1 == name || a.0 == known).map(|a| &a.2)
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.get(name)?.number()
    }

    /// Puts what `new` finds in place of the values of this element and those directly in it.
    pub fn resolve(&mut self, mut new: impl FnMut(&Value) -> Option<Value>) {
        for a in self.attrs.iter_mut().chain(self.children.iter_mut().flat_map(|c| &mut c.attrs)) {
            if let Some(v) = new(&a.2) {
                a.2 = v;
            }
        }
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
}

/// The root element of a binary XML file.
pub fn xml(b: &[u8]) -> Option<Node> {
    if u16_at(b, 0)? != 0x0003 {
        return None;
    }
    let (mut text, mut ids) = (Pool::default(), &b[..0]);
    let mut open: Vec<Node> = vec![Node::default()];
    for (kind, head, c) in chunks(b, u16_at(b, 2)? as usize) {
        match kind {
            0x0001 => text = Pool(c),
            0x0180 => ids = &c[head..],
            0x0102 => {
                let mut n = Node { name: text.get(u32_at(c, head + 4)?).unwrap_or_default(), ..Default::default() };
                let (start, size, count) = (u16_at(c, head + 8)? as usize, u16_at(c, head + 10)? as usize, u16_at(c, head + 12)?);
                for i in 0..count as usize {
                    let a = head + start + i * size;
                    let name = u32_at(c, a + 4)?;
                    let (id, kind, data) = (u32_at(ids, name as usize * 4).unwrap_or(0), u8_at(c, a + 15)?, u32_at(c, a + 16)?);
                    let whole = VERSION.contains(&id) && matches!(kind, 0x10 | 0x11);
                    let v = if whole { Some(Value::Text(data.to_string())) } else { value(kind, data, |i| text.get(i)) };
                    if let Some(v) = v {
                        n.attrs.push((id, text.get(name).unwrap_or_default(), v));
                    }
                }
                // Deeper than any real one: refuse rather than overflow the stack later
                if open.len() > 60 {
                    return None;
                }
                open.push(n);
            }
            0x0103 if open.len() > 1 => {
                let n = open.pop()?;
                open.last_mut()?.children.push(n);
            }
            _ => {}
        }
    }
    open.into_iter().next()?.children.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// `data` with nothing but zeros put in at `gap.0`, `gap.1` of them; counts what is read.
    struct Long {
        data: Vec<u8>,
        gap: (u64, u64),
        at: u64,
        read: Arc<AtomicU64>,
    }

    impl Read for Long {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            for o in out.iter_mut() {
                let i = if self.at < self.gap.0 { self.at } else { self.at.saturating_sub(self.gap.1).max(self.gap.0) };
                *o = if (self.gap.0..self.gap.0 + self.gap.1).contains(&self.at) { 0 } else { self.data[i as usize] };
                self.at += 1;
            }
            self.read.fetch_add(out.len() as u64, Ordering::Relaxed);
            Ok(out.len())
        }
    }

    impl Seek for Long {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            let SeekFrom::Start(n) = to else { panic!("{to:?}") };
            self.at = n;
            Ok(n)
        }
    }

    #[test]
    fn little_of_a_large_table_is_read() {
        let mut zip = zip::ZipArchive::new(Cursor::new(include_bytes!("../testdata/icon.apk"))).unwrap();
        let mut small = Vec::new();
        zip.by_name("resources.arsc").unwrap().read_to_end(&mut small).unwrap();
        // Another chunk of 150 MB before the package
        let gap = 150_000_000;
        let at = u16_at(&small, 2).unwrap() as usize;
        let at = at + u32_at(&small, at + 4).unwrap() as usize;
        assert_eq!(u16_at(&small, at), Some(0x0200));
        let mut data = small.clone();
        data.splice(at..at, [0x99, 0, 8, 0].into_iter().chain((gap as u32 + 8).to_le_bytes()));
        let read = Arc::new(AtomicU64::new(0));
        let size = data.len() as u64 + gap;
        let long = Table::within(Box::new(Long { data, gap: (at as u64 + 8, gap), at: 0, read: read.clone() }), 0, size);
        let small = Table::new(small);
        let mut found = 0;
        for id in (1..=6).flat_map(|t| (0..8).map(move |i| 0x7F00_0000 | t << 16 | i)) {
            for text in [true, false] {
                let v = small.best(id, text);
                assert_eq!(long.best(id, text), v, "{id:x}");
                found += v.is_some() as u32;
            }
        }
        assert!(found >= 8, "{found}");
        assert!(read.load(Ordering::Relaxed) < 20_000, "{read:?}");
    }
}
