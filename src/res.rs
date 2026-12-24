//! The compiled resources of an APK: `resources.arsc` and binary XML. Only what finding an app's
//! name and icon takes. Files come from other people's apps: everything is read with bounds checks.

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
        if u32_at(b, 16)? & 0x100 != 0 {
            let mut len = || -> Option<usize> {
                let a = u8_at(b, at)? as usize;
                at += 1;
                if a & 0x80 == 0 {
                    return Some(a);
                }
                at += 1;
                Some((a & 0x7F) << 8 | u8_at(b, at - 1)? as usize)
            };
            len()?;
            let n = len()?;
            return Some(String::from_utf8_lossy(b.get(at..at + n)?).into_owned());
        }
        let mut n = u16_at(b, at)? as usize;
        at += 2;
        if n & 0x8000 != 0 {
            n = (n & 0x7FFF) << 16 | u16_at(b, at)? as usize;
            at += 2;
        }
        let units: Vec<u16> = b.get(at..at.checked_add(n.checked_mul(2)?)?)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(String::from_utf16_lossy(&units))
    }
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

fn value(kind: u8, data: u32, text: &Pool) -> Option<Value> {
    let complex = || (data & 0xFFFF_FF00) as i32 as f32 / 256.0 / [1.0, 128.0, 32768.0, 8_388_608.0][(data >> 4 & 3) as usize];
    Some(match kind {
        0x01 | 0x07 if data != 0 => Value::Ref(data),
        0x03 => Value::Text(text.get(data)?),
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
    /// The best picture has the most; one that fits every screen goes first.
    pub fn rank(&self) -> (bool, u16, u16) {
        let density = match self.density {
            ANY_DPI => u16::MAX,
            NO_DPI => 160,
            d => d,
        };
        (!self.night, density, self.sdk)
    }
}

pub struct Table(Vec<u8>);

impl Table {
    pub fn new(data: Vec<u8>) -> Self {
        Table(data)
    }

    /// Every value of resource `id`.
    pub fn find(&self, id: u32) -> Vec<(Config, Value)> {
        let mut out = Vec::new();
        let top = u16_at(&self.0, 2).unwrap_or(12) as usize;
        let mut text = Pool::default();
        for (kind, head, c) in chunks(&self.0, top) {
            match kind {
                0x0001 => text = Pool(c),
                0x0200 if u32_at(c, 8) == Some(id >> 24) => {
                    for (kind, head, c) in chunks(c, head) {
                        if kind == 0x0201 && u8_at(c, 8).map(u32::from) == Some(id >> 16 & 0xFF) {
                            out.extend(entry(c, head, id & 0xFFFF, &text));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn entry(c: &[u8], head: usize, index: u32, text: &Pool) -> Option<(Config, Value)> {
    let (flags, count, start) = (u8_at(c, 9)?, u32_at(c, 12)?, u32_at(c, 16)? as usize);
    let index = index as usize;
    let offset = if flags & 1 != 0 {
        let at = (0..count as usize).map(|i| head + i * 4).take_while(|i| i + 4 <= c.len()).find(|&i| u16_at(c, i) == Some(index as u16))?;
        u16_at(c, at + 2)? as usize * 4
    } else if index >= count as usize {
        return None;
    } else if flags & 2 != 0 {
        u16_at(c, head + index * 2).filter(|&o| o != 0xFFFF)? as usize * 4
    } else {
        u32_at(c, head + index * 4).filter(|&o| o != u32::MAX)? as usize
    };
    let at = start.checked_add(offset)?;
    let (size, flags) = (u16_at(c, at)? as usize, u16_at(c, at + 2)?);
    let v = if flags & 8 != 0 {
        // Compact: the type is in the flags and the data where the key would be
        value((flags >> 8) as u8, u32_at(c, at + 4)?, text)?
    } else if flags & 1 != 0 {
        return None;
    } else {
        value(u8_at(c, at + size + 3)?, u32_at(c, at + size + 4)?, text)?
    };
    let g = c.get(20..head)?;
    let config = Config { language: [u8_at(g, 8)?, u8_at(g, 9)?], density: u16_at(g, 14)?, night: u8_at(g, 29).unwrap_or(0) & 0x30 == 0x20, sdk: u16_at(g, 24).unwrap_or(0) };
    Some((config, v))
}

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
            "drawable" => 0x0101_0199,
            _ => u32::MAX,
        };
        self.attrs.iter().find(|a| a.1 == name || a.0 == known).map(|a| &a.2)
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.get(name)?.number()
    }

    /// Puts what `new` finds in place of the values of this element and those directly in it.
    pub fn resolve(&mut self, new: impl Fn(&Value) -> Option<Value>) {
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
                    let v = value(u8_at(c, a + 15)?, u32_at(c, a + 16)?, &text);
                    if let Some(v) = v {
                        n.attrs.push((u32_at(ids, name as usize * 4).unwrap_or(0), text.get(name).unwrap_or_default(), v));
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
